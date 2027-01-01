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

thread_local! {
    static ACKNOWLEDGED: std::sync::Arc<tokio::sync::Notify> = Default::default();
}

fn event_traced(event: &str, _: Option<&str>) {
    if event.contains("result=acknowledged ") || event.contains("result=stale_ack ") {
        ACKNOWLEDGED.with(|ack| ack.notify_one());
    }
}

#[test]
fn recovery_locator_same_epoch_replacement_revises_present() -> TestResult {
    run("locator_same_epoch_present", async |h| {
        same_epoch(h, true, false).await
    })
}

#[test]
fn recovery_locator_same_epoch_replacement_revises_tombstone() -> TestResult {
    run("locator_same_epoch_absent", async |h| {
        same_epoch(h, false, false).await
    })
}

#[test]
fn recovery_locator_retired_ack_cannot_deliver_replacement_send() -> TestResult {
    run("locator_stale_ack", async |h| {
        same_epoch(h, true, true).await
    })
}

#[test]
fn g1loc_pg_revoked_registration_cannot_bind() -> TestResult {
    run("locator_revoked_bind", async |h| {
        let assignment = channel_assignment(h).await?;
        h.root
            .revoke_node_registration(h.node.fact())
            .await
            .map_err(debug)?;
        let result = DurabilityRoot::bind_recovery_locator_assignment(
            &h.pool,
            &assignment,
            h.node.fact(),
            EPOCH,
            SOURCE,
        )
        .await;
        assert!(
            matches!(result, Err(crate::durability::DurabilityError::Unavailable)),
            "{result:?}"
        );
        Ok(())
    })
}

#[test]
fn g1loc_pg_revoked_reporter_cannot_poll_offline_logout() -> TestResult {
    run("locator_revoked_poll", async |h| {
        use super::recovery_locator_postgres::offline_logout;

        bind_assignment(h).await?;
        super::engnpc2_live_transport::fresh(h).await?;
        let peer = Peer::new().await?;
        let _reporter = reporter::start(
            &h.root,
            channel_assignment(h).await?,
            h.node.fact(),
            EPOCH,
            SOURCE.into(),
            peer.descriptor()?,
            CancellationToken::new(),
        )
        .ok_or("reporter")?;
        let (body, mut response) = peer.receive().await?;
        assert_eq!(body["present"], true);
        offline_logout(h, true).await?;
        Peer::respond(&mut response, 409).await?;
        drop(response);
        assert!(
            tokio::time::timeout(Duration::from_secs(3), peer.listener.accept())
                .await
                .is_err(),
            "revoked reporter opened a connection for the offline tombstone",
        );
        assert_eq!(row(h).await?["delivered_revision"], 0);
        Ok(())
    })
}

#[test]
fn g1loc_pg_epoch_replacement_fences_ack_before_new_poll() -> TestResult {
    run("locator_ack_before_poll", async |h| {
        bind_assignment(h).await?;
        super::engnpc2_live_transport::fresh(h).await?;
        let assignment = channel_assignment(h).await?;
        let peer = Peer::new().await?;
        let old = reporter::start(
            &h.root,
            assignment.clone(),
            h.node.fact(),
            EPOCH,
            SOURCE.into(),
            peer.descriptor()?,
            CancellationToken::new(),
        )
        .ok_or("reporter")?;
        let (first, mut ack) = peer.receive().await?;
        assert_eq!(first["assignment_epoch"], EPOCH);

        // Change only the Platform binding, keeping the same live registration
        // and scope generation. The replacement has yet to poll the outbox.
        DurabilityRoot::bind_recovery_locator_assignment(
            &h.pool,
            &assignment,
            h.node.fact(),
            EPOCH + 1,
            SOURCE,
        )
        .await?;
        Peer::respond(&mut ack, 200).await?;
        drop(ack);
        let acknowledged = ACKNOWLEDGED.with(std::sync::Arc::clone);
        tokio::time::timeout(Duration::from_secs(2), acknowledged.notified()).await?;
        drop(old);
        assert_eq!(
            row(h).await?["delivered_revision"],
            0,
            "old epoch delivered the pending row"
        );

        let _new = reporter::start(
            &h.root,
            assignment,
            h.node.fact(),
            EPOCH + 1,
            SOURCE.into(),
            peer.descriptor()?,
            CancellationToken::new(),
        )
        .ok_or("replacement reporter")?;
        let second = peer.exchange(200).await?;
        assert_eq!(second["assignment_epoch"], EPOCH + 1);
        let revision = first["locator_revision"]
            .as_i64()
            .ok_or("initial revision")?
            + 1;
        assert_eq!(second["locator_revision"], revision);
        assert_delivered(h, revision).await
    })
}

async fn channel_assignment(h: &Harness) -> TestResult<RuntimeScopeAssignment> {
    h.root
        .read_runtime_scope_assignment(fixture::scope()?)
        .await
        .map_err(debug)?
        .ok_or_else(|| "Channel assignment".into())
}

pub(super) async fn assert_upgrade_tombstone(h: &Harness) -> TestResult {
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    let (assignment, node) = replace_owner(h).await?;
    let generation = assignment.ownership_generation;
    let peer = Peer::new().await?;
    let _reporter = reporter::start(
        &h.root,
        assignment,
        node.fact(),
        EPOCH,
        SOURCE.into(),
        peer.descriptor()?,
        CancellationToken::new(),
    )
    .ok_or("replacement reporter")?;
    let body = peer.exchange(200).await?;
    assert_eq!(body["assignment_epoch"], EPOCH);
    assert_eq!(body["scope_ownership_generation"], generation);
    assert_eq!(
        body["present"], false,
        "upgrade republished a terminal session as present"
    );
    assert_eq!(body["locator_revision"], 3);
    assert_delivered(h, 3).await
}

async fn same_epoch(h: &Harness, present: bool, stale_ack: bool) -> TestResult {
    bind_assignment(h).await?;
    super::engnpc2_live_transport::fresh(h).await?;
    if !present {
        use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
        use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId};
        let session = GameSessionId::decode(&fixture::id(50)).map_err(debug)?;
        let transport = AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?;
        let account = super::recovery_locator_postgres::uuid(40);
        assert!(matches!(
            FreshAdmissionStore::from_root(h.root.clone())
                .release_logout_session(session, &account, transport)
                .await?,
            ExpiredLossReleaseV1::Released { .. }
        ));
    }
    let original = h
        .root
        .read_runtime_scope_assignment(fixture::scope()?)
        .await
        .map_err(debug)?
        .ok_or("original assignment")?;
    let first_peer = Peer::new().await?;
    let first_reporter = reporter::start(
        &h.root,
        original,
        h.node.fact(),
        EPOCH,
        SOURCE.into(),
        first_peer.descriptor()?,
        CancellationToken::new(),
    )
    .ok_or("first reporter")?;
    let (first, mut awaiting_ack) = first_peer.receive().await?;
    assert_eq!(first["present"], present);
    let mut first_reporter = Some(first_reporter);
    if !stale_ack {
        drop(first_reporter.take());
    }
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    let (replacement, node) = replace_owner(h).await?;
    let generation = replacement.ownership_generation;
    let second_peer = Peer::new().await?;
    let second_source = "locator-test-replacement";
    let _second_reporter = reporter::start(
        &h.root,
        replacement,
        node.fact(),
        EPOCH,
        second_source.into(),
        second_peer.descriptor()?,
        CancellationToken::new(),
    )
    .ok_or("replacement reporter")?;
    let (second, mut replacement_ack) = second_peer.receive().await?;
    assert_eq!(second["assignment_epoch"], first["assignment_epoch"]);
    assert_eq!(second["present"], present);
    assert_eq!(second["scope_ownership_generation"], generation);
    assert_eq!(second["source_authority"], second_source);
    assert_eq!(second["committed_at"], first["committed_at"]);
    if stale_ack {
        Peer::respond(&mut awaiting_ack, 200).await?;
        drop(awaiting_ack);
        let acknowledged = ACKNOWLEDGED.with(std::sync::Arc::clone);
        tokio::time::timeout(Duration::from_secs(2), acknowledged.notified()).await?;
        assert_eq!(
            row(h).await?["delivered_revision"],
            0,
            "stale ack delivered a replacement send"
        );
    }
    let revision = first["locator_revision"].as_i64().ok_or("first revision")? + 1;
    assert_eq!(
        second["locator_revision"], revision,
        "rebound payload must advance the revision"
    );
    Peer::respond(&mut replacement_ack, 200).await?;
    drop(replacement_ack);
    assert_delivered(h, revision).await
}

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
        assert_eq!(body["locator_revision"], 3);
        assert_eq!(body["present"], false);
        assert_delivered(h, 3).await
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
        assert_eq!(body["locator_revision"], 3);
        assert_eq!(body["present"], false);
        assert_delivered(h, 3).await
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

    fn descriptor(
        &self,
    ) -> TestResult<std::sync::Arc<tokio::sync::Mutex<RecoveryLocatorDescriptor>>> {
        let descriptor = RecoveryLocatorDescriptor::new(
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
        )?;
        Ok(std::sync::Arc::new(tokio::sync::Mutex::new(descriptor)))
    }

    async fn exchange(&self, status: u16) -> TestResult<Value> {
        let (body, mut stream) = self.receive().await?;
        Self::respond(&mut stream, status).await?;
        Ok(body)
    }

    async fn receive(&self) -> TestResult<(Value, PeerStream)> {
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
            Ok((serde_json::from_slice(&request)?, stream))
        })
        .await?
    }

    async fn respond(stream: &mut PeerStream, status: u16) -> std::io::Result<()> {
        let body = if status == 200 {
            r#"{"contract_version":1,"result":"accepted"}"#
        } else {
            ""
        };
        stream.write_all(format!("HTTP/1.1 {status} Result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await
    }
}

type PeerStream = BufReader<tokio_rustls::server::TlsStream<tokio::net::TcpStream>>;
