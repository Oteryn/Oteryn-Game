//! W04 player scenario, derived from the matrix row, the 2026-10-28 re-audit,
//! and the production raid scheduler/runner named there:
//!
//! 1. Admit an ordinary node-boot character and send RAID_SCHEDULE_QUERY; expect
//!    an accepted, well-formed empty or current durable schedule projection.
//! 2. Send a malformed RAID_SCHEDULE_QUERY payload; expect a rejected command,
//!    the negotiated refusal detail, and then a successful query proving the refusal changed no state.
//! 3. Remain admitted and repeatedly send RAID_SCHEDULE_QUERY while the server's
//!    schedule runner evaluates the catalogue; expect a transition to the
//!    `raid:badger` running state and a raid warning/advance ServerMessage delta
//!    when the selected definition contains an announcement.
//! 4. Keep querying through the wave; expect committed_steps to advance and
//!    active_creatures to become nonzero, proving the server realized a spawn.
//! 5. Keep querying through completion; expect running=false with the raid key,
//!    committed steps, and persistent active creature count retained.
//! 6. Log out, obtain a fresh admission for the same character, query again, and
//!    expect exactly the completed durable projection observed before logout.
use super::client_row_w04::matches_malformed_query_refusal;
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::raid_schedule::{
    CAPABILITY_RAID_SCHEDULE_V1, COMMAND_TYPE_RAID_SCHEDULE_QUERY, RaidScheduleState,
    decode_raid_schedule_state,
};
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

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
    let result = verdict::indexed_timeout(
        Duration::from_secs(190),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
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
    // A busy server refuses this read as retryable `busy`; the session layer drops that body
    // (`gated_command`), so the query sees an empty Rejected reply.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let reply = loop {
        let reply = exchange(client, &[]).await?;
        if reply.status != CommandStatus::Rejected
            || !reply.payload.is_empty()
            || tokio::time::Instant::now() >= deadline
        {
            break reply;
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    if reply.status != CommandStatus::Accepted {
        return Err(
            format!("raid query observed={reply:?} server-needed=accepted-schedule-query").into(),
        );
    }
    decode_raid_schedule_state(&reply.payload)
        .map_err(|error| format!("raid query observed=malformed-state:{error:?}").into())
}

/// The raid whose lifecycle this row follows.
const RAID: &str = "raid:badger";

/// Every announcement the catalogue authors for [`RAID`].
fn authored_announcements() -> TestResult<std::collections::BTreeSet<String>> {
    let catalogue = oteryn_gameplay_encounter_rules::raid::RaidCatalogue::embedded()
        .map_err(|error| format!("raid catalogue: {error:?}"))?;
    let raid = catalogue
        .records()
        .iter()
        .find(|raid| raid.key == RAID)
        .ok_or("the raid catalogue lacks the row's raid")?;
    Ok(raid
        .variants
        .iter()
        .flat_map(|variant| &variant.announcements)
        .map(|announcement| announcement.text.clone())
        .collect())
}

fn take_raid_notice(
    client: &mut DevClientSession,
    authored: &std::collections::BTreeSet<String>,
) -> Option<ServerMessage> {
    client
        .take_events()
        .into_iter()
        .find_map(|event| match event {
            oteryn_dev_client::SessionEvent::ServerMessage(delta) => match delta.value {
                ServerMessage::Warning(ref text) | ServerMessage::Advance(ref text)
                    if authored.contains(text) =>
                {
                    Some(delta.value)
                }
                ServerMessage::Warning(_)
                | ServerMessage::Advance(_)
                | ServerMessage::StatusText(_)
                | ServerMessage::BossDefeated(_)
                | ServerMessage::PartyLoot(_)
                | ServerMessage::LeaderMonsterKilled { .. } => None,
            },
            _ => None,
        })
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let mut client = connect_world(clients, 0xb4).await?;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_RAID_SCHEDULE_V1)
    {
        return Err("step=initial-query observed=capability-149-not-selected server-needed=bundle-world-raid-capability".into());
    }

    let initial = query(&mut client).await?;
    row.pass("initial-query", &format!("state={initial:?}"));

    let refused = exchange(&mut client, &[0]).await?;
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
    row.pass("malformed-refusal", "status=Rejected state=unchanged");

    let authored = authored_announcements()?;
    client.take_events();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(175);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut noticed = false;
    let mut running = None;
    let mut spawned = None;
    let completed = loop {
        if let Some(notice) = take_raid_notice(&mut client, &authored) {
            noticed = true;
            if !row.passed.contains("announcement") {
                row.pass("announcement", &format!("delta={notice:?}"));
            }
        }
        let state = query(&mut client).await?;
        if state.running && running.is_none() {
            if state.raid_key != RAID {
                return Err(
                    format!("step=schedule-fired observed=unexpected-key:{state:?}").into(),
                );
            }
            row.pass("schedule-fired", &format!("state={state:?}"));
            running = Some(state.clone());
        }
        if let Some(started) = &running
            && state.running
            && state.committed_steps > started.committed_steps
            && state.active_creatures > 0
            && spawned.is_none()
        {
            row.pass(
                "wave-spawn",
                &format!("started={started:?} advanced={state:?}"),
            );
            spawned = Some(state.clone());
        }
        if running.is_some() && !state.running {
            let Some(spawned) = &spawned else {
                return Err(format!(
                    "step=wave-spawn observed=raid-completed-without-observed-step-advance:{state:?} server-needed=committed-steps-advance-and-active-creatures"
                )
                .into());
            };
            if state.raid_key != RAID
                || state.committed_steps < spawned.committed_steps
                || state.active_creatures < spawned.active_creatures
            {
                return Err(format!(
                    "step=completion observed={state:?} wave-spawn={spawned:?} server-needed=stopped-badger-with-retained-progress-and-creatures"
                )
                .into());
            }
            row.pass(
                "completion",
                &format!("wave-spawn={spawned:?} completed={state:?}"),
            );
            break state;
        }
        if tokio::time::Instant::now() >= deadline {
            let step = if running.is_none() {
                "schedule-fired"
            } else if spawned.is_none() {
                "wave-spawn"
            } else {
                "completion"
            };
            return Err(format!("step={step} observed=timeout:last-state:{state:?}:notice={noticed} server-needed=due-raid-lifecycle").into());
        }
        client.service_liveness(Duration::from_secs(1)).await?;
    };

    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=fresh-admission observed=logout-refused".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xb5).await?;
    let restored = query(&mut fresh).await?;
    if restored != completed {
        return Err(format!(
            "step=fresh-admission observed=state-mismatch:{completed:?}->{restored:?}"
        )
        .into());
    }
    row.pass("fresh-admission", &format!("state={restored:?}"));
    if !noticed {
        return Err(format!(
            "step=announcement observed=no-authored-notice authored={} server-needed=scheduled-raid-with-announcement",
            authored.len()
        )
        .into());
    }
    Ok(())
}
