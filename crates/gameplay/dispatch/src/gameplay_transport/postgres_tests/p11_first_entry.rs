use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId, GameSessionState};
use crate::gameplay_transport::composed_admission::{
    FINAL_ENTRY_PROBE, FRESH_ENTRY_BARRIER, FinalEntryProbe, FreshEntryBarrier,
};
use crate::gameplay_transport::connection::{
    ConnectionIdentifiers, LivenessPolicy, admit_frame, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::read_frame;
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, MessageType, decode_protocol_error, decode_wire_envelope,
    encode_client_bootstrap,
};
use std::sync::Arc;
use std::time::Duration;

struct FreshIds;

impl ConnectionIdentifiers for FreshIds {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}

#[test]
fn p11_first_entry_after_release_reaches_live_start_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("p11-first-entry", || {
        let mut result = Ok(());
        let lines = oteryn_error_codes::capture(|| {
            result = run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "p11_first_entry", true, false)
                        .await?;
                let result = scenario(&harness, false).await;
                let cleanup = harness.cleanup().await;
                result.and(cleanup)
            });
        });
        result.map_err(|error| {
            let entry_trace: Vec<_> = lines
                .iter()
                .filter(|line| {
                    line.contains("event=admission_entry_decision")
                        || line.contains("event=join_progress")
                })
                .collect();
            format!("{error}; entry trace: {entry_trace:?}")
        })?;
        if !lines
            .iter()
            .any(|line| line.contains("event=connection_live_started"))
        {
            return Err("first entry did not reach live start".into());
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })
}

#[test]
fn p11_final_session_observation_retries_busy_holder_without_replaying_entry_postgres() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("p11-final-session-holder", || {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "p11_final_session_holder", true, false)
                    .await?;
            let result = scenario(&harness, true).await;
            let cleanup = harness.cleanup().await;
            result.and(cleanup)
        })
    })?;
    // A missing PostgreSQL opt-in, failed SnapshotCommit, or failed cleanup never emits this.
    eprintln!(
        "POSTGRES_CASE_COMPLETED p11_final_session_observation_retries_busy_holder_without_replaying_entry_postgres"
    );
    Ok(())
}

async fn scenario(harness: &Harness, hold_at_final_session: bool) -> TestResult {
    let recovery = RecoverySource::start(harness).await?;
    let prior = prepare_owned_session_request(harness).await?;
    let binding = prior.binding();
    let previous = binding.candidate_session;
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    store
        .release_logout_session(previous, &binding.account_id, binding.transport)
        .await?;
    assert_eq!(
        store.current_session_at(previous).await?.0.session_state(),
        GameSessionState::Terminal
    );

    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let dependencies = Dependencies::new()?;
    let mut owner = dependencies.owner(harness, &authority);
    owner.evidence = &recovery.evidence;
    let token = RecoverySource::fresh_token(91)?;
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: binding.initial_commit().map_err(debug)?.character_id(),
        admission_material: token.as_bytes(),
        client_build_id: "p11-first-entry",
        supported_capabilities: &[],
    })?;

    let barrier = Arc::new(FreshEntryBarrier::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let admission = async {
        let admission = FRESH_ENTRY_BARRIER.scope(
            barrier.clone(),
            Box::pin(admit_frame(&mut server, &frame, &owner, &FreshIds)),
        );
        let result = if hold_at_final_session {
            contend_at_final_session(owner.root.issue_ready_semantic_pass(), admission).await?
        } else {
            admission.await
        };
        // On the refusal path the read never signals success. Release the writer
        // after admission returns so the server can still send the held-entry error.
        barrier.finished_resolving.notify_one();
        admit_result(result)
    };
    let block_writer = async {
        barrier.resolving.notified().await;
        let mut writer = harness.pool.begin().await?;
        // A writer on an unrelated admission relation conflicts with the old
        // reconciliation lock, while the committed-session reads can proceed.
        sqlx::query("LOCK TABLE game_durability_reconnect_attempts IN ROW EXCLUSIVE MODE")
            .execute(&mut *writer)
            .await?;
        barrier.writer_locked.notify_one();
        barrier.finished_resolving.notified().await;
        writer.rollback().await?;
        barrier.writer_released.notify_one();
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (admitted, ()) = tokio::time::timeout(Duration::from_secs(35), async {
        tokio::try_join!(admission, block_writer)
    })
    .await
    .map_err(|_| "first admission or writer synchronization timed out")??;
    assert_ne!(admitted.game_session_id, previous);

    let serving = async {
        let end = Box::pin(serve_admitted(
            &mut server,
            admitted,
            &owner,
            LivenessPolicy {
                interval: Duration::from_millis(100),
                missed_limit: 3,
            },
        ))
        .await;
        drop(server);
        end
    };
    let entering = async move {
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotCommit => return Ok::<(), Box<dyn std::error::Error>>(()),
                MessageType::ProtocolError => {
                    let error = decode_protocol_error(envelope.payload())?;
                    return Err(format!(
                        "first entry refused: {:?}: E{}",
                        admitted.first_entry, error.error_code
                    )
                    .into());
                }
                _ => {}
            }
        }
    };
    let (_, entry) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serving, entering)
    })
    .await
    .map_err(|_| "first connection did not finish serving the join")?;
    entry
}

async fn contend_at_final_session<T, H>(
    checkout: impl std::future::Future<Output = Result<H, crate::durability::DurabilityError>>,
    admission: impl std::future::Future<Output = T>,
) -> Result<T, Box<dyn std::error::Error>> {
    use crate::gameplay_transport::logout::{
        DURABILITY_RETRY_ATTEMPTS, DURABILITY_RETRY_BARRIER, DurabilityRetryAttempts, RetryBarrier,
    };

    const STAGE: &str = "entry_final_session";
    let probe = Arc::new(FinalEntryProbe::default());
    let retry_barrier = RetryBarrier::default();
    let retry = Arc::new(DurabilityRetryAttempts {
        second_attempt_started: tokio::sync::Notify::new(),
        attempts: std::sync::atomic::AtomicUsize::new(0),
    });
    let admission = FINAL_ENTRY_PROBE.scope(
        probe.clone(),
        DURABILITY_RETRY_BARRIER.scope(
            (STAGE, std::cell::Cell::new(Some(retry_barrier.clone()))),
            DURABILITY_RETRY_ATTEMPTS.scope((STAGE, retry.clone()), admission),
        ),
    );
    tokio::pin!(admission);
    tokio::select! {
        _ = &mut admission => return Err("admission ended before observing the final session".into()),
        () = probe.before_observe.0.notified() => {}
    }
    assert_eq!(probe.preflights.get(), 1);
    assert_eq!(probe.placements.get(), 0);
    let holder = checkout.await.map_err(debug)?;
    probe.before_observe.1.notify_one();
    tokio::select! {
        _ = &mut admission => return Err("admission ended instead of retrying HolderBusy".into()),
        () = retry_barrier.0.notified() => {}
        () = probe.before_observe.0.notified() => return Err("admission replayed preflight instead of retrying the final observation".into()),
    }
    drop(holder);
    retry_barrier.1.notify_one();
    let result = tokio::select! {
        result = &mut admission => result,
        () = probe.before_observe.0.notified() => return Err("admission replayed preflight after the second final observation".into()),
    };
    assert_eq!(retry.attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(probe.preflights.get(), 1);
    assert_eq!(probe.placements.get(), 1);
    Ok(result)
}

fn admit_result(
    result: Result<
        crate::gameplay_transport::connection::AdmittedSession,
        crate::gameplay_transport::connection::ConnectionEnd,
    >,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    result.map_err(|error| format!("fresh admission did not commit: {error:?}").into())
}
