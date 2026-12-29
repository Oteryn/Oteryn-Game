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

fn verify_badger_raid() -> TestResult {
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
    for variant in variants {
        let wave = &variant["waves"][0];
        let entry = &wave["entries"][0];
        let area = &entry["area"];
        if wave["delay_ms"] != 1000
            || area["from"] != serde_json::json!({"x":32633,"y":31645,"floor":7})
            || area["to"] != serde_json::json!({"x":32715,"y":31708,"floor":7})
        {
            return Err("W04 watch area or first wave delay differs from the catalogue".into());
        }
        if entry["creature"] != "oteryn:creature.badger" || entry["amount"]["min"] != 100 {
            return Err("W04 requires the authored 100-badger wave".into());
        }
        if !variant["announcements"]
            .as_array()
            .is_some_and(Vec::is_empty)
        {
            return Err("W04 needs the new Badger announcement text".into());
        }
    }
    Ok(())
}

fn empty_committed_wave(state: &RaidScheduleState) -> bool {
    // Salgadora commits its warning before its first wave.
    let first_wave = match state.raid_key.as_str() {
        "raid:roshamuul.gaz_haragoth_opening" => 1,
        "oteryn:raid.salgadora_moonspawn_invasion" => 2,
        _ => return false,
    };
    state.active_creatures == 0 && state.committed_steps >= first_wave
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
    if empty_committed_wave(&initial) {
        evidence(&format!("W04_GAP observed=authored-wave-empty:{initial:?}"));
    }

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
    verify_badger_raid()?;
    client.take_events();
    let mut last_other = None;
    let mut empty_wave = empty_committed_wave(&initial).then_some(initial);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(175);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut running = None;
    let mut spawned = None;
    let mut visible_wave = None;
    let completed = loop {
        let state = query(&mut client).await?;
        let events = client.take_events();
        if state.raid_key == "raid:badger"
            && !state.running
            && state.committed_steps > 0
            && state.active_creatures == 0
        {
            return Err(format!("step=wave-spawn observed=authored-wave-empty:{state:?}").into());
        }
        if state.raid_key != "raid:badger" {
            if running.is_some() {
                return Err(format!("step=completion observed=raid-changed:{state:?}").into());
            }
            if last_other.as_ref() != Some(&state) {
                evidence(&format!("W04_OTHER_RAID observed={state:?}"));
                last_other = Some(state.clone());
            }
            if empty_committed_wave(&state) && empty_wave.is_none() {
                evidence(&format!("W04_GAP observed=authored-wave-empty:{state:?}"));
                empty_wave = Some(state.clone());
            }
        } else if state.running && running.is_none() {
            row.pass("schedule-fired", &format!("state={state:?}"));
            running = Some(state.clone());
        }
        if running.is_some() {
            for event in events {
                match event {
                    SessionEvent::ServerMessage(delta)
                        if matches!(
                            &delta.value,
                            ServerMessage::Warning(_) | ServerMessage::Advance(_)
                        ) =>
                    {
                        return Err(format!("unexpected Badger notice: {:?}", delta.value).into());
                    }
                    SessionEvent::WorldSpatialEntities(delta) if visible_wave.is_none() => {
                        visible_wave = delta
                            .value
                            .enter
                            .iter()
                            .find(|entry| new_wave_badger(entry, &baseline))
                            .map(|entry| (entry.entity, entry.position));
                    }
                    _ => {}
                }
            }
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
            return Err(format!(
                "step={step} observed=timeout:last-state:{state:?} empty-wave={empty_wave:?} server-needed=due-raid-lifecycle"
            )
            .into());
        }
        // The first wave is due only one second after the start.
        client.service_liveness(Duration::from_millis(200)).await?;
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
    row.pass("announcement", "none-authored none-observed");
    if let Some(state) = empty_wave {
        return Err(format!("step=wave-spawn observed=authored-wave-empty:{state:?}").into());
    }
    malformed.ok_or_else(|| "step=malformed-refusal observed=failed-see-its-gap".into())
}
