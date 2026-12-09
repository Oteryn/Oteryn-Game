use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug};
use crate::durability::DurabilityRoot;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, NodeIncarnationProof,
    OperationKey, RuntimeScopeAssignment,
};
use crate::native_admission_source::recovery_locator::RecoveryLocatorDescriptor;
use oteryn_foundation::CancellationToken;
use production_server::node::uuid_text;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::Value;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use super::recovery_locator_postgres::{EPOCH, SOURCE, bind_assignment, exercise_offline, run};
use super::recovery_locator_reconnect::tls;

// Exercise the production polling loop against the same TLS transport used by a node.
#[path = "../../../src/node/recovery_locator.rs"]
mod reporter;

fn event_traced(_: &str, _: Option<&str>) {}

#[test]
fn recovery_locator_current_owner_delivers_retired_owner_offline_logout() -> TestResult {
    run("locator_owner_move", async |h| {
        exercise_offline(h, true).await?;
        let (assignment, node) = replace_owner(h).await?;
        let generation = assignment.ownership_generation;
        let peer = Peer::new().await?;
        let stop = CancellationToken::new();
        let _reporter = reporter::start(
            &h.root,
            assignment,
            node.fact(),
            EPOCH + 1,
            SOURCE.into(),
            peer.descriptor()?,
            stop,
        )
        .ok_or("locator reporter")?;
        let body = peer
            .exchange(200)
            .await
            .expect("new owner must report the pending logout");
        assert_eq!(body["assignment_epoch"], EPOCH + 1);
        assert_eq!(body["scope_ownership_generation"], generation);
        assert_eq!(body["locator_revision"], 2);
        assert_eq!(body["present"], false);
        assert_delivered(h, 2).await
    })
}

#[test]
fn recovery_locator_replacement_delivers_the_retired_holder_release() -> TestResult {
    run("locator_retired_release", async |h| {
        bind_assignment(h).await?;
        super::engnpc2_live_transport::fresh(h).await?;
        h.root
            .revoke_node_registration(h.node.fact())
            .await
            .map_err(debug)?;
        let world = fixture::scope()?.world_id();
        crate::durability::world_reset::test_support::seed_retiring(&h.pool, world).await?;
        let reset = h
            .root
            .retiring_world_reset(world)
            .await?
            .ok_or("retiring World")?;
        let (assignment, node) = replace_owner(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        assert!(
            h.root
                .retire_world_reset_ground(&authority, &node, &reset)
                .await
                .map_err(debug)?
        );
        let peer = Peer::new().await?;
        let generation = assignment.ownership_generation;
        let _reporter = reporter::start(
            &h.root,
            assignment,
            node.fact(),
            EPOCH + 1,
            SOURCE.into(),
            peer.descriptor()?,
            CancellationToken::new(),
        )
        .ok_or("locator reporter")?;
        let body = peer
            .exchange(200)
            .await
            .expect("new owner must report the retired holder release");
        assert_eq!(body["assignment_epoch"], EPOCH + 1);
        assert_eq!(body["scope_ownership_generation"], generation);
        assert_eq!(body["locator_revision"], 2);
        assert_eq!(body["present"], false);
        assert_delivered(h, 2).await
    })
}

#[test]
fn recovery_locator_conflict_leaves_row_untouched_and_retries() -> TestResult {
    run("locator_retry_conflict", async |h| {
        bind_assignment(h).await?;
        super::engnpc2_live_transport::fresh(h).await?;
        let before = row(h).await?;
        let peer = Peer::new().await?;
        let assignment = h
            .root
            .read_runtime_scope_assignment(fixture::scope()?)
            .await
            .map_err(debug)?
            .ok_or("Channel assignment")?;
        let _reporter = reporter::start(
            &h.root,
            assignment,
            h.node.fact(),
            EPOCH,
            SOURCE.into(),
            peer.descriptor()?,
            CancellationToken::new(),
        )
        .ok_or("locator reporter")?;
        let first = peer.exchange(409).await?;
        let started = tokio::time::Instant::now();
        let retry = peer.exchange(409).await.expect("conflict must be retried");
        assert!(started.elapsed() >= Duration::from_secs(1));
        assert_eq!(retry, first);
        assert_eq!(row(h).await?, before);
        assert_eq!(peer.exchange(200).await?, first);
        assert_delivered(h, 1).await
    })
}

async fn replace_owner(h: &Harness) -> TestResult<(RuntimeScopeAssignment, NodeIncarnationProof)> {
    let scope = fixture::scope()?;
    let node = fixture::register(&h.root, 2).await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("former Channel assignment")?;
    let result = h
        .writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([78; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                target: node.fact(),
                predecessor,
            },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(change) = result else {
        return Err("replacement not committed".into());
    };
    Ok((change.assignment, node))
}

async fn row(h: &Harness) -> TestResult<Value> {
    Ok(
        sqlx::query_scalar("SELECT to_jsonb(o) FROM game_recovery_locator_outbox o")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn assert_delivered(h: &Harness, revision: i64) -> TestResult {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if row(h).await?["delivered_revision"] == revision {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await??;
    Ok(())
}

struct Peer {
    listener: TcpListener,
    acceptor: tokio_rustls::TlsAcceptor,
    root: CertificateDer<'static>,
}

impl Peer {
    async fn new() -> TestResult<Self> {
        let (server, root) = tls(b"http/1.1")?;
        Ok(Self {
            listener: TcpListener::bind("127.0.0.1:0").await?,
            acceptor: tokio_rustls::TlsAcceptor::from(server),
            root,
        })
    }

    fn descriptor(&self) -> TestResult<RecoveryLocatorDescriptor> {
        Ok(RecoveryLocatorDescriptor::new(
            ("127.0.0.1".into(), self.listener.local_addr()?.port()),
            "source.test".into(),
            vec![self.root.clone()],
            vec![CertificateDer::from(
                include_bytes!("../spell-save-tls-fixture/client.der").to_vec(),
            )],
            PrivateKeyDer::try_from(
                include_bytes!("../spell-save-tls-fixture/client-key.der").to_vec(),
            )?,
            &[],
        )?)
    }

    async fn exchange(&self, status: u16) -> TestResult<Value> {
        tokio::time::timeout(Duration::from_secs(5), async {
            let (tcp, _) = self.listener.accept().await?;
            let mut stream = BufReader::new(self.acceptor.accept(tcp).await?);
            let mut line = String::new();
            let mut length = 0;
            loop {
                line.clear();
                if stream.read_line(&mut line).await? == 0 {
                    return Err("incomplete report".into());
                }
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.strip_prefix("Content-Length: ") {
                    length = value.trim().parse()?;
                }
            }
            assert!(length <= 1024);
            let mut request = vec![0; length];
            stream.read_exact(&mut request).await?;
            let body = if status == 200 { r#"{"contract_version":1,"result":"accepted"}"# } else { "" };
            stream.write_all(format!("HTTP/1.1 {status} Result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await?;
            Ok(serde_json::from_slice(&request)?)
        }).await?
    }
}
