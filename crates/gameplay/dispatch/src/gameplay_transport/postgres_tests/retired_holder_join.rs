use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::{run_async, with_fixture};
use super::{Dependencies, TestResult};
use crate::durability::DurabilityRoot;
use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId, MessageType};
use crate::gameplay_transport::composed_admission::{FRESH_ENTRY_BARRIER, FreshEntryBarrier};
use crate::gameplay_transport::connection::join_recovery::{JOIN_RECOVERY, JoinRecovery};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ConnectionIdentifiers, IDLE_LIVENESS, admit_frame_by, serve_admitted_by,
};
use crate::gameplay_transport::tcp_tls::read_frame;
use std::sync::Arc;

struct Identifiers;
impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}

#[test]
fn retired_holder_join_commits_snapshot_postgres() -> TestResult {
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "join_retired", true, false).await?;
        with_fixture(h, exercise).await
    })
}

async fn exercise(h: &Harness) -> TestResult {
    let source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
    )?;
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };
    let mut runtime = super::fresh_fixture::fresh::Source::new(now)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let dependencies = Dependencies::new()?;
    let mut owner = dependencies.owner(h, &authority);
    owner.evidence = &source.evidence;
    let token = super::house_transfer_fixtures::RecoverySource::fresh_token(91)?;
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "retired-holder-join",
            supported_capabilities: &[],
        },
    )
    .map_err(debug)?;

    let barrier = Arc::new(FreshEntryBarrier::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let deadline = tokio::time::Instant::now() + DurabilityRoot::MAX_BOOT_PASS_DEADLINE;
    let connect = JOIN_RECOVERY.scope(JoinRecovery::default(), async {
        let admitted = FRESH_ENTRY_BARRIER
            .scope(
                barrier.clone(),
                admit_frame_by(&mut server, &frame, &owner, &Identifiers, deadline),
            )
            .await
            .map_err(debug)?;
        let end =
            serve_admitted_by(&mut server, admitted, &owner, IDLE_LIVENESS, Some(deadline)).await;
        drop(server);
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    });
    let retire = async {
        barrier.resolving.notified().await;
        // Both commits are durable. Only new connections to this fixture database
        // pay the cold login cost, longer than one retry backoff.
        sqlx::raw_sql(
            "CREATE FUNCTION cold_login() RETURNS event_trigger LANGUAGE plpgsql AS $$
            BEGIN PERFORM pg_sleep(0.35); END $$;
            CREATE EVENT TRIGGER cold_login ON login EXECUTE FUNCTION cold_login()",
        )
        .execute(&h.pool)
        .await?;
        let mut holder = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
        holder.close_on_drop();
        drop(holder);
        assert!(!h.root.is_ready());
        barrier.writer_released.notify_one();
        barrier.writer_locked.notify_one();
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let peer = async {
        let first = read_frame(&mut client).await?;
        let first = crate::foundation::decode_wire_envelope(&first).map_err(debug)?;
        assert_eq!(first.message_type(), MessageType::ServerAccepted);
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::ProtocolError {
                let error = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
                    .map_err(debug)?;
                return Err(format!(
                    "generation {} E{}",
                    envelope.connection_generation(),
                    error.error_code
                )
                .into());
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                assert_eq!(envelope.connection_generation(), 1);
                break;
            }
        }
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout_at(deadline, async { tokio::try_join!(connect, retire, peer) }).await??;
    Ok(())
}
