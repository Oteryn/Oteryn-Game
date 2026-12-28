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
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent, WorldSpatialEntity};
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
    "wave-visible",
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

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) {
    character_prep::declare_seeded(
        "W04.full",
        "badger-wave-area-placement",
        "The bundled World has no walkable way from the temple to the Badger wave area",
    );
    let mut row = Row::new();
    let result = verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(&mut row, clients, fixture))).await;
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
        .settled_reply(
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

fn take_raid_notice(client: &mut DevClientSession) -> Option<ServerMessage> {
    client
        .take_events()
        .into_iter()
        .find_map(|event| match event {
            oteryn_dev_client::SessionEvent::ServerMessage(delta) => match delta.value {
                message @ (ServerMessage::Warning(_) | ServerMessage::Advance(_)) => Some(message),
                ServerMessage::StatusText(_)
                | ServerMessage::BossDefeated(_)
                | ServerMessage::PartyLoot(_) | ServerMessage::LeaderMonsterKilled { .. } => None,
            },
            _ => None,
        })
}

// The Badger wave in content/encounters/raids/catalogue.json is a random area
// spawn on source floor 7 (protocol floor -7). Only part of it fits in one view.
fn badger_wave_area(at: TilePos) -> bool {
    at.floor == -7 && (32633..=32715).contains(&at.x) && (31645..=31708).contains(&at.y)
}

/// The walkable tile nearest the middle of the area, inside a protection zone when it has one.
fn badger_watch_start(world: &BundleWorld) -> Option<TilePos> {
    (32633..=32715)
        .flat_map(|x| (31645..=31708).map(move |y| TilePos { x, y, floor: -7 }))
        .filter(|&at| {
            world.enterable(at)
                && world.facts().house_id(at).is_none()
                && route(world, at, |to| to != at && badger_wave_area(to)).is_some()
        })
        .min_by_key(|at| {
            let safe = world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| tile.protection_zone());
            (!safe, at.x.abs_diff(32674).max(at.y.abs_diff(31676)))
        })
}

fn new_wave_badger(entity: &WorldSpatialEntity, before: &std::collections::BTreeSet<EntityRef>) -> bool {
    creature_sweep::creature_named(entity, "Badger")
        && !before.contains(&entity.entity)
        && tile(entity.position).is_ok_and(badger_wave_area)
}

fn badger_raid_announces() -> TestResult<bool> {
    fn find(value: &serde_json::Value) -> Option<&serde_json::Value> {
        match value {
            serde_json::Value::Object(map)
                if map.get("key").is_some_and(|key| key == "raid:badger") =>
            {
                Some(value)
            }
            serde_json::Value::Object(map) => map.values().find_map(find),
            serde_json::Value::Array(items) => items.iter().find_map(find),
            _ => None,
        }
    }
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/encounters/raids/catalogue.json"
    )))?;
    let variants = find(&catalogue)
        .and_then(|raid| raid["variants"].as_array())
        .filter(|variants| !variants.is_empty())
        .ok_or("raid:badger absent from the raid catalogue")?;
    Ok(variants.iter().any(|variant| {
        variant["announcements"]
            .as_array()
            .is_none_or(|announcements| !announcements.is_empty())
    }))
}

async fn journey(
    row: &mut Row,
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) -> TestResult {
    let mut client = connect_world(clients, 0xb4).await?;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_RAID_SCHEDULE_V1)
    {
        return Err("step=initial-query observed=capability-149-not-selected server-needed=bundle-world-raid-capability".into());
    }

    let initial = query(&mut client).await?;
    row.pass("initial-query", &format!("state={initial:?}"));

    // The raid needs nothing from this refusal, so it is watched whatever the refusal showed.
    let malformed = character_prep::part("W04", "malformed-refusal", 30, async {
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
    Ok(())
    })
    .await;

    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes, &pin, WorldId::decode(&clients.world)?, ChannelId::decode(&clients.channel)?,
    )?;
    let start = badger_watch_start(world)
        .ok_or("step=wave-spawn need=walkable-tile-in-the-authored-badger-wave-area")?;
    fixture
        .relocate(clients, &mut client, start, "raid:badger")
        .await?;
    let path = route(world, start, |at| at != start && badger_wave_area(at))
        .ok_or("step=wave-spawn need=walkable-route-to-authored-badger-wave-area")?;
    walk(&mut client, world, &path).await?;
    let baseline = client.world_entities().ok_or("missing pre-wave spatial view")?
        .iter().map(|entry| entry.entity).collect();
    // Keep queued announcement frames from the walk. Spatial frames from the walk
    // may show existing wildlife, so only observe wave entries from here onward.
    let mut notice = take_raid_notice(&mut client);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(175);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut noticed = false;
    let mut running = None;
    let mut spawned = None;
    let mut visible_wave = None;
    let completed = loop {
        for event in client.take_events() {
            match event {
                SessionEvent::ServerMessage(delta)
                    if matches!(&delta.value, ServerMessage::Warning(_) | ServerMessage::Advance(_)) =>
                {
                    notice = Some(delta.value);
                }
                SessionEvent::WorldSpatialEntities(delta) if visible_wave.is_none() => {
                    visible_wave = delta.value.enter.iter()
                        .find(|entry| new_wave_badger(entry, &baseline))
                        .map(|entry| (entry.entity, entry.position));
                }
                _ => {}
            }
        }
        if let Some(notice) = notice.take() {
            noticed = true;
            if !row.passed.contains("announcement") {
                row.pass("announcement", &format!("delta={notice:?}"));
            }
        }
        let state = query(&mut client).await?;
        if state.running && running.is_none() {
            if state.raid_key != "raid:badger" {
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
            let Some((entity, at)) = visible_wave else {
                return Err("step=wave-visible observed=no-new-badger-in-authored-area-and-floor".into());
            };
            row.pass("wave-visible", &format!("entity={entity:?} position={at:?}"));
            let Some(spawned) = &spawned else {
                return Err(format!(
                    "step=wave-spawn observed=raid-completed-without-observed-step-advance:{state:?} server-needed=committed-steps-advance-and-active-creatures"
                )
                .into());
            };
            if state.raid_key != "raid:badger"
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
    // The authored Badger raid announces nothing, so silence is right until its content says otherwise.
    if !noticed && !badger_raid_announces()? {
        row.pass("announcement", "none-authored none-observed");
        noticed = true;
    }
    if !noticed {
        return Err("step=announcement observed=no-warning-or-advance-delta server-needed=scheduled-raid-with-announcement".into());
    }
    malformed.ok_or_else(|| "step=malformed-refusal observed=failed-see-its-gap".into())
}
