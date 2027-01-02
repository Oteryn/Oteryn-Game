use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId, GameSessionState};
use crate::gameplay_transport::composed_admission::{
    FIRST_ENTRY_LANE, FRESH_ENTRY_BARRIER, FirstEntryLaneProbe, FreshEntryBarrier,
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
                let result = scenario(&harness).await;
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

/// Every monster cast takes the spell lane, so on a populated Channel the predecessor moves
/// at every attempt of a login to prove its loaded state. The state is not loaded again, and after
/// three such attempts the login keeps the lane for its proof.
#[test]
fn first_entry_keeps_its_loaded_state_across_monster_casts_postgres() -> TestResult {
    proves_its_state_under_the_lane("first_entry_lane", 0)
}

/// A login that keeps the lane may not queue for the connection. A busy one is asked again
/// within the lane turn; it does not end the entry and load the whole state anew.
#[test]
fn first_entry_asks_again_for_a_busy_connection_under_the_lane_postgres() -> TestResult {
    proves_its_state_under_the_lane("first_entry_lane_busy", 3)
}

fn proves_its_state_under_the_lane(name: &'static str, refusals: u32) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("first-entry-lane", move || {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(admin, name, true, false).await?;
            let probe = FirstEntryLaneProbe {
                casts: usize::MAX,
                refusals: std::cell::Cell::new(refusals),
                ..FirstEntryLaneProbe::default()
            };
            let result = FIRST_ENTRY_LANE
                .scope(probe, async {
                    scenario(&harness).await?;
                    let loads = FIRST_ENTRY_LANE.with(|probe| probe.interventions.borrow().clone());
                    if loads.len() != 3 || loads.iter().any(|load| *load != loads[0]) {
                        return Err(format!(
                            "a monster cast restarted the state load: loads at each cast {loads:?}"
                        )
                        .into());
                    }
                    if FIRST_ENTRY_LANE.with(|probe| probe.refusals.get()) != 0 {
                        return Err("the kept lane never met the busy connection".into());
                    }
                    Ok(())
                })
                .await;
            let cleanup = harness.cleanup().await;
            result.and(cleanup)
        })
    })
}

async fn scenario(harness: &Harness) -> TestResult {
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
        let result = FRESH_ENTRY_BARRIER
            .scope(
                barrier.clone(),
                Box::pin(admit_frame(&mut server, &frame, &owner, &FreshIds)),
            )
            .await;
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

fn admit_result(
    result: Result<
        crate::gameplay_transport::connection::AdmittedSession,
        crate::gameplay_transport::connection::ConnectionEnd,
    >,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    result.map_err(|error| format!("fresh admission did not commit: {error:?}").into())
}
