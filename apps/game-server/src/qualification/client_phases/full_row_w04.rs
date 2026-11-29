//! W04 player scenario, derived from the matrix row, the 2026-10-28 re-audit,
//! and the production raid scheduler/runner named there:
//!
//! 1. Admit an ordinary node-boot character and send RAID_SCHEDULE_QUERY; expect
//!    an accepted, well-formed empty or current durable schedule projection.
//! 2. Send a malformed RAID_SCHEDULE_QUERY payload; expect a rejected command,
//!    the negotiated refusal detail, and then a successful query proving the refusal changed no state.
//! 3. Remain admitted and repeatedly send RAID_SCHEDULE_QUERY while the server's
//!    schedule runner evaluates the catalogue; expect a transition to the
//!    `raid:badger` running state and verify the Global Badger raid is unannounced.
//! 4. Keep querying through the wave; expect committed_steps to advance and
//!    active_creatures to become nonzero, proving the server realized a spawn.
//! 5. Keep querying through completion; expect running=false with the raid key,
//!    committed steps, and persistent active creature count retained.
//! 6. Log out, obtain a fresh admission for the same character, query again, and
//!    expect exactly the completed durable projection observed before logout.
use super::client_row_w04::{
    RaidObservation, arm_badger_fixture, assert_badger_slot, assert_raid_commit, badger_slot,
    log_malformed_refusal, matches_malformed_query_refusal, observe_query, require_badger_fixture,
};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::raid_schedule::{
    CAPABILITY_RAID_SCHEDULE_V1, COMMAND_TYPE_RAID_SCHEDULE_QUERY, RaidScheduleState,
    decode_raid_schedule_state,
};

const ROW_BUDGET: Duration = Duration::from_secs(190);

const ACTIONS: &[&str] = &[
    "initial-query",
    "malformed-refusal",
    "schedule-fired",
    "announcement",
    "wave-spawn",
    "completion",
    "fresh-admission",
];

struct Row {
    passed: std::collections::BTreeSet<&'static str>,
    invalid: bool,
    started: std::time::Instant,
}

impl Row {
    fn new() -> Self {
        Self {
            passed: std::collections::BTreeSet::new(),
            invalid: false,
            started: std::time::Instant::now(),
        }
    }

    fn pass(&mut self, action: &'static str, detail: &str) {
        if !ACTIONS.contains(&action) || !self.passed.insert(action) {
            self.invalid = true;
            return;
        }
        evidence(&format!("W04_CHECK {action} PASS {detail}"));
    }

    fn finish(self, result: TestResult) {
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!("W04_GAP step={action} observed=not-completed"));
            }
        }
        if let Err(error) = &result {
            evidence(&format!("W04_GAP observed={error}"));
        }
        let complete = !self.invalid
            && result.is_ok()
            && ACTIONS.iter().all(|action| self.passed.contains(action));
        evidence(&format!(
            "e2e_all scenario=W04.full status={} seconds={:.3}",
            if complete { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result =
        verdict::indexed_timeout(ROW_BUDGET, verdict::observe(journey(&mut row, clients))).await;
    row.finish(match result {
        Ok(result) => result,
        Err(_) => Err(
            "step=schedule-fired observed=journey-deadline server-needed=eligible-raid-firing"
                .into(),
        ),
    });
}

async fn exchange(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .gated_command(
            CAPABILITY_RAID_SCHEDULE_V1,
            COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            payload,
        )
        .await?)
}

async fn query(client: &mut DevClientSession) -> TestResult<RaidScheduleState> {
    let reply = exchange(client, &[]).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(
            format!("raid query observed={reply:?} server-needed=accepted-schedule-query").into(),
        );
    }
    decode_raid_schedule_state(&reply.payload)
        .map_err(|error| format!("raid query observed=malformed-state:{error:?}").into())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let relog_deadline = tokio::time::Instant::now() + ROW_BUDGET;
    let mut client = connect_world(clients, 0xb4).await?;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_RAID_SCHEDULE_V1)
    {
        return Err("step=initial-query observed=capability-149-not-selected server-needed=bundle-world-raid-capability".into());
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(175);
    let mut observation = RaidObservation::begin(&mut client, clients, deadline).await?;
    let initial = query(&mut client).await?;
    if !initial.raid_key.is_empty()
        || initial.running
        || initial.committed_steps != 0
        || initial.active_creatures != 0
    {
        return Err(format!("step=initial-query observed=non-idle-raid-state:{initial:?}").into());
    }
    row.pass("initial-query", &format!("state={initial:?}"));

    let refused = exchange(&mut client, &[0]).await?;
    log_malformed_refusal(
        refused.command_id,
        refused.server_sequence,
        refused.status,
        &refused.payload,
    );
    if refused.status != CommandStatus::Rejected
        || !matches_malformed_query_refusal(client.selected_capabilities(), &refused.payload)
    {
        return Err(format!(
            "step=malformed-refusal observed={refused:?} server-needed=malformed-query-refusal"
        )
        .into());
    }
    let after_refusal = query(&mut client).await?;
    if after_refusal != initial {
        return Err(format!(
            "step=malformed-refusal observed=state-changed:{initial:?}->{after_refusal:?}"
        )
        .into());
    }
    row.pass(
        "malformed-refusal",
        "status=Rejected detail=NotPossible state=unchanged",
    );

    observation.drain(&mut client)?;
    let slot = badger_slot(clients).await?;
    arm_badger_fixture("W04.full")?;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut saw_running = false;
    let mut spawned = None;
    let completed = loop {
        let (reply, state, _refusals) =
            observe_query(&mut client, &mut observation, clients, deadline).await?;
        if state.running && state.committed_steps == 0 {
            if state.raid_key != "raid:badger" || state.active_creatures != 0 || spawned.is_some() {
                return Err(format!("unexpected pre-wave Badger state: {state:?}").into());
            }
            assert_raid_commit(&client, &reply, &state)?;
            if !saw_running {
                row.pass(
                    "schedule-fired",
                    &format!("sequence={} state={state:?}", reply.server_sequence),
                );
            }
            saw_running = true;
        } else if state.running {
            if state.raid_key != "raid:badger"
                || state.committed_steps != 1
                || state.active_creatures != 100
            {
                return Err(format!("unexpected running Badger wave: {state:?}").into());
            }
            assert_raid_commit(&client, &reply, &state)?;
            if !saw_running {
                row.pass(
                    "schedule-fired",
                    &format!("sequence={} state={state:?}", reply.server_sequence),
                );
            }
            saw_running = true;
            if spawned.is_none() {
                row.pass(
                    "wave-spawn",
                    &format!("sequence={} state={state:?}", reply.server_sequence),
                );
                spawned = Some(reply.server_sequence);
            }
        } else if !state.raid_key.is_empty() {
            let wave_sequence =
                spawned.ok_or("completed raid before observing its running wave")?;
            if reply.server_sequence <= wave_sequence
                || state.raid_key != "raid:badger"
                || state.committed_steps != 2
                || state.active_creatures != 100
            {
                return Err(format!("unexpected Badger completion: {state:?}").into());
            }
            assert_raid_commit(&client, &reply, &state)?;
            row.pass(
                "completion",
                &format!(
                    "wave_sequence={wave_sequence} sequence={} state={state:?}",
                    reply.server_sequence
                ),
            );
            break state;
        } else if saw_running || state.committed_steps != 0 || state.active_creatures != 0 {
            return Err(format!("unexpected idle Badger projection: {state:?}").into());
        }
        if tokio::time::Instant::now() >= deadline {
            let step = if spawned.is_none() {
                "wave-spawn"
            } else {
                "completion"
            };
            return Err(format!(
                "step={step} observed=timeout:last-state:{state:?} server-needed=due-raid-lifecycle"
            )
            .into());
        }
        client.service_liveness(Duration::from_secs(1)).await?;
    };

    observation.drain(&mut client)?;
    require_badger_fixture("W04.full")?;
    assert_badger_slot(clients, slot).await?;
    let session = client.join_snapshot().game_session_id;
    observation.logout(client, clients).await?;
    let mut fresh = admit_character(clients, 0xb5, 1).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("step=fresh-admission observed=reused-session".into());
    }
    let mut fresh_observation = RaidObservation::begin(&mut fresh, clients, relog_deadline).await?;
    observation.assert_relog(&fresh_observation)?;
    let restored = query(&mut fresh).await?;
    if restored != completed {
        return Err(format!(
            "step=fresh-admission observed=state-mismatch:{completed:?}->{restored:?}"
        )
        .into());
    }
    row.pass("fresh-admission", &format!("state={restored:?}"));
    fresh_observation.drain(&mut fresh)?;
    row.pass(
        "announcement",
        "Global Badger raid has no warning or advance",
    );
    Ok(())
}
