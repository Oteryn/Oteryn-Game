//! P22d (live tracker refresh on kill progress):
//! 1. Admit the node-boot character, track a race and note its kill count.
//! 2. Walk to a compiled spawn of that race, kill one creature and wait for the live frames.
//! 3. Verify the pushed tracker update and read the same kill count after logout and relog.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, SessionEvent};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightModes};
use oteryn_protocol_oteryn::{CommandStatus, cyclopedia_tracker as tr};

const RAT: &str = "oteryn:creature.rat";
// The verified retreat road west of the compiled Rat spawn.
const STAGING_TILE: TilePos = TilePos {
    x: 32475,
    y: 32169,
    floor: -7,
};

const RAT_SPAWN: TilePos = TilePos {
    x: 32491,
    y: 32169,
    floor: -7,
};
const RAT_LANDING: TilePos = TilePos {
    x: 32490,
    y: 32169,
    floor: -7,
};

fn selected(client: &DevClientSession) -> TestResult {
    expect(
        client
            .selected_capabilities()
            .contains(&tr::CAPABILITY_CYCLOPEDIA_TRACKER_V1),
        "capability",
        "needed=capability-197-selected-at-join",
    )
}

/// One tracker command; the reply snapshot is `None` for an empty refusal payload.
async fn call(
    client: &mut DevClientSession,
    command: u32,
    request: &tr::TrackerRequest,
) -> TestResult<(
    CommandStatus,
    Option<tr::TrackerSnapshot>,
    Vec<u8>,
    u64,
    u64,
)> {
    let payload =
        tr::encode_request(request).ok_or("step=encode;observed=request-not-encodable")?;
    let reply = client
        .session_mut()
        .gated_command(tr::CAPABILITY_CYCLOPEDIA_TRACKER_V1, command, &payload)
        .await?;
    let snapshot = if reply.payload.is_empty() {
        None
    } else {
        Some(
            tr::decode_snapshot(&reply.payload)
                .ok_or("step=decode;observed=undecodable-tracker-snapshot")?,
        )
    };
    Ok((
        reply.status,
        snapshot,
        reply.payload,
        reply.server_sequence,
        reply.command_id,
    ))
}

fn change(action: tr::TrackerAction, key: &str) -> tr::TrackerRequest {
    tr::TrackerRequest::Change {
        action,
        creature_key: key.to_owned(),
    }
}

async fn read(
    client: &mut DevClientSession,
    command: u32,
) -> TestResult<Option<tr::TrackerSnapshot>> {
    let (status, list, _, _, _) = call(client, command, &tr::TrackerRequest::Read).await?;
    expect(status == CommandStatus::Accepted, "read", status)?;
    Ok(list)
}

fn rat_count(snapshot: Option<&tr::TrackerSnapshot>) -> TestResult<Option<u32>> {
    let list = snapshot
        .filter(|list| !list.boss)
        .ok_or("missing Bestiary snapshot")?;
    let mut rats = list
        .entries
        .iter()
        .filter(|entry| entry.creature_key == RAT);
    let count = rats.next().map(|entry| entry.kill_count);
    if rats.next().is_some() {
        return Err("duplicate Rat entries in Bestiary snapshot".into());
    }
    Ok(count)
}

fn matches_rat_spawn(entity: &oteryn_dev_client::WorldSpatialEntity) -> bool {
    entity.kind == EntityKind::Creature
        && entity
            .display_name
            .is_some_and(|name| name.as_str() == Ok("Rat"))
        && tile(entity.position).ok() == Some(RAT_SPAWN)
}

async fn walk_to_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    expect(
        spawns
            .sources
            .iter()
            .filter(|source| source.floor == RAT_SPAWN.floor)
            .flat_map(|source| &source.points)
            .any(|point| {
                point.x == RAT_SPAWN.x
                    && point.y == RAT_SPAWN.y
                    && spawns
                        .creatures
                        .get(point.creature as usize)
                        .is_some_and(|entry| entry.key == RAT)
            }),
        "compiled-rat-spawn",
        RAT_SPAWN,
    )?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at == RAT_LANDING
    })
    .ok_or("step=route;observed=no-reachable-rat-landing")?;
    let (rat, attempts) = walk_path(client, world, path, false).await?;
    let rat = rat.ok_or("step=hunt;observed=planned-spawn-empty")?;
    let landing = tile(client.world_spatial().actor_position)?;
    let target_position = tile(rat.position)?;
    expect(
        landing == RAT_LANDING
            && landing.floor == target_position.floor
            && u32::from(landing.x.abs_diff(target_position.x))
                + u32::from(landing.y.abs_diff(target_position.y))
                == 1,
        "adjacent-rat-landing",
        (landing, rat.entity, target_position, attempts.len()),
    )?;
    evidence(&format!(
        "p22d planned_spawn={RAT_SPAWN:?} landing={landing:?} entity={:?}",
        rat.entity
    ));
    Ok(rat)
}

fn corpse_for_target(
    corpse: Option<oteryn_dev_client::EntityRef>,
    actor: crate::foundation::ExactActorRef,
) -> bool {
    corpse.is_some_and(|corpse| corpse.identity == actor.corpse_identity())
}

fn tracker_event(event: &SessionEvent) -> bool {
    matches!(event, SessionEvent::GatedSnapshotReplaced(delta)
        if delta.value.domain_id == tr::STATE_DOMAIN_CYCLOPEDIA_TRACKER)
}

fn check_collateral(event: &SessionEvent, phase: &str) -> TestResult {
    expect(
        !matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::InventoryCapacity(_)
        ),
        phase,
        event,
    )
}

fn reject_tracker_pushes(client: &mut DevClientSession, phase: &str) -> TestResult {
    for event in client.take_events() {
        expect(!tracker_event(&event), phase, "unexpected tracker push")?;
        check_collateral(&event, phase)?;
    }
    let duplicates = client.session_mut().take_duplicate_outcomes();
    expect(duplicates.is_empty(), phase, duplicates)
}

fn check_refresh_order(cast_sequence: u64, sequence: u64, already_seen: bool) -> TestResult {
    expect(
        !already_seen && sequence > cast_sequence,
        "live-refresh-order",
        (cast_sequence, sequence, already_seen),
    )
}

fn check_fresh_rat_count(count: Option<u32>) -> TestResult {
    expect(count == Some(0), "fresh-rat-count", count)
}

fn check_death_precedes_refresh(leave: u64, corpse: u64, tracker: u64) -> TestResult {
    expect(
        tracker > leave.max(corpse),
        "tracker-before-exact-death-frames",
        (leave, corpse, tracker),
    )
}

fn step_server_timestamp(
    log: &std::path::Path,
    start: u64,
    session: u128,
    command: u64,
    disposition: StepDisposition,
) -> TestResult<u64> {
    use std::io::{BufRead, Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(log)?;
    file.seek(SeekFrom::Start(start))?;
    let marker = format!(
        "SEAM_EVIDENCE qualified_step session={session:032x} command={command} disposition={disposition:?} server_ts_ms="
    );
    let mut receipt = None;
    for line in std::io::BufReader::new(file.take(512 * 1024)).lines() {
        let line = line?;
        if let Some(stamp) = line.strip_prefix(&marker) {
            expect(
                receipt.replace(stamp.parse::<u64>()?).is_none(),
                "duplicate-step-receipt",
                command,
            )?;
        }
    }
    receipt.ok_or_else(|| format!("missing server step receipt for command {command}").into())
}

async fn walk_path(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: Vec<StepDirection>,
    sanctuary: bool,
) -> TestResult<(
    Option<oteryn_dev_client::WorldSpatialEntity>,
    Vec<oteryn_dev_client::StepOutcome>,
)> {
    const MAX_OCCUPIED_RESENDS: u8 = 2;
    const OCCUPIED_WAIT: Duration = Duration::from_secs(8);
    let log = std::path::PathBuf::from(required("NODE_BOOT_CAST_EVIDENCE_LOG")?);
    let session = u128::from_be_bytes(*client.join_snapshot().game_session_id.as_bytes());
    let mut resends_left = MAX_OCCUPIED_RESENDS;
    let mut target = None;
    let mut attempts = Vec::new();
    let route_started = std::time::Instant::now();
    let mut route_steps = 0;
    let mut route_wait_ms = 0_u64;
    for direction in path {
        let view = client.world_entities().ok_or("missing approach view")?;
        if target.is_none() {
            let mut rats = view.iter().filter(|entity| matches_rat_spawn(entity));
            target = rats.next().map(|rat| rat.entity);
            expect(rats.next().is_none(), "ambiguous-rat-at-spawn", RAT_SPAWN)?;
        }
        let before = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, before, direction).ok_or("step=route;observed=no-landing")?;
        let mut retry = None;
        loop {
            let offset = std::fs::metadata(&log)?.len();
            let outcome = client.step(direction).await?;
            attempts.push(outcome.clone());
            if outcome.disposition != StepDisposition::Moved {
                let timestamp = step_server_timestamp(
                    &log,
                    offset,
                    session,
                    outcome.command_id,
                    outcome.disposition,
                )?;
                evidence(&format!(
                    "p22d movement refusal server_ts_ms={timestamp} receipt={outcome:?}"
                ));
            }

            if let Some((blocker, blocked_command, blocked_ts)) = retry.take() {
                let server_ts = step_server_timestamp(
                    &log,
                    offset,
                    session,
                    outcome.command_id,
                    outcome.disposition,
                )?;
                evidence(&format!(
                    "p22d Retry substep=resend entity={blocker:?} blocked_command={blocked_command} blocked_server_ts_ms={blocked_ts} command={} tile={expected:?} disposition={:?} server_ts_ms={server_ts}",
                    outcome.command_id, outcome.disposition
                ));
            }
            if outcome.disposition != StepDisposition::Blocked {
                expect(
                    outcome.status == CommandStatus::Accepted
                        && outcome.disposition == StepDisposition::Moved
                        && outcome.world_spatial_delta.is_some()
                        && tile(client.world_spatial().actor_position)? == expected,
                    "walk",
                    (expected, &outcome),
                )?;
                if sanctuary {
                    route_steps += 1;
                    route_wait_ms += u64::from(outcome.step_wait_ms);
                    let elapsed = route_started.elapsed().as_secs_f64();
                    evidence(&format!(
                        "p22d route-step from={before:?} to={expected:?} direction={direction:?} command={} server_sequence={} server_step_wait_ms={} confirmed_steps={route_steps} elapsed_s={elapsed:.3} steps_per_s={:.3} cumulative_server_wait_ms={route_wait_ms}",
                        outcome.command_id,
                        outcome.result_server_sequence,
                        outcome.step_wait_ms,
                        f64::from(route_steps) / elapsed,
                    ));
                }
                verdict::Harness::global().progress("p22d-verified-step");
                client
                    .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                    .await?;
                reject_tracker_pushes(client, "tracker-during-walk")?;
                break;
            }

            let blocker = {
                let view = client.world_entities().ok_or("missing blocker view")?;
                let mut occupants = view.iter().filter_map(|entity| {
                    (entity.kind == EntityKind::Creature
                        && tile(entity.position).ok() == Some(expected))
                    .then_some(entity.entity)
                });
                let blocker = harness_support::route_occupant(
                    outcome.status == CommandStatus::Accepted
                        && outcome.world_spatial_delta.is_none()
                        && outcome.world_object_overlay_delta.is_none()
                        && tile(client.world_spatial().actor_position)? == before,
                    occupants.by_ref(),
                )?;
                expect(
                    occupants.next().is_none(),
                    "ambiguous-step-blocker",
                    expected,
                )?;
                blocker
            };
            let blocked_ts = step_server_timestamp(
                &log,
                offset,
                session,
                outcome.command_id,
                outcome.disposition,
            )?;
            expect(
                resends_left > 0,
                "walk-resend-limit",
                (blocker, expected, blocked_ts),
            )?;
            resends_left -= 1;
            evidence(&format!(
                "p22d Retry substep=wait entity={blocker:?} command={} tile={expected:?} server_ts_ms={blocked_ts}",
                outcome.command_id
            ));
            let hostile = sanctuary
                && client
                    .world_entities()
                    .and_then(|view| view.get(&blocker))
                    .and_then(|entity| entity.display_name)
                    .is_some_and(|name| name.as_str() == Ok("Snake"));
            let mut hostile_killed = false;
            let melee_start = std::fs::metadata(&log)?.len();
            if hostile {
                let selected = client.session_mut().attack_target(Some(&blocker)).await?;
                expect(
                    selected.disposition == AttackIntentDisposition::Ok,
                    "route-hostile-target",
                    selected,
                )?;
                evidence(&format!(
                    "p22d route-hostile entity={blocker:?} server_ts_ms={blocked_ts} command={}",
                    selected.command_id
                ));
            }
            let deadline = tokio::time::Instant::now() + OCCUPIED_WAIT;
            loop {
                if hostile && !hostile_killed {
                    use std::io::{BufRead, Read, Seek, SeekFrom};
                    let mut file = std::fs::File::open(&log)?;
                    file.seek(SeekFrom::Start(melee_start))?;
                    let marker = melee_marker(blocker);
                    for line in std::io::BufReader::new(file.take(512 * 1024)).lines() {
                        let line = line?;
                        if let Some(fields) = line.strip_prefix(&marker) {
                            let (at, _, _, after, source) = melee_receipt(fields)?;
                            if after == 0 && source == session {
                                hostile_killed = true;
                                evidence(&format!(
                                    "p22d route-hostile-dead entity={blocker:?} server_ts_us={at}"
                                ));
                                break;
                            }
                        }
                    }
                }
                let view = client.world_entities().ok_or("missing blocker view")?;
                let departed = view.get(&blocker).is_none_or(|entity| {
                    tile(entity.position)
                        .ok()
                        .is_some_and(|position| position != expected)
                });
                let clear = !view.iter().any(|entity| {
                    matches!(
                        entity.kind,
                        EntityKind::Creature | EntityKind::Player | EntityKind::Npc
                    ) && tile(entity.position).ok() == Some(expected)
                });
                if departed && clear && (!hostile || hostile_killed) {
                    break;
                }
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                expect(
                    !remaining.is_zero(),
                    "walk-occupied-timeout",
                    (blocker, expected, blocked_ts),
                )?;
                client
                    .service_liveness(remaining.min(Duration::from_millis(250)))
                    .await?;
                reject_tracker_pushes(client, "tracker-during-occupied-wait")?;
            }
            if hostile {
                let cleared = client.session_mut().attack_target(None).await?;
                expect(
                    cleared.disposition == AttackIntentDisposition::Ok,
                    "clear-route-hostile-target",
                    cleared,
                )?;
            }
            expect(
                tile(client.world_spatial().actor_position)? == before,
                "walk-retry-origin",
                before,
            )?;
            retry = Some((blocker, outcome.command_id, blocked_ts));
        }
    }
    let view = client
        .world_entities()
        .ok_or("missing final approach view")?;
    let rat = match target {
        Some(id) => view.get(&id).copied(),
        None => {
            let mut rats = view.iter().filter(|entity| matches_rat_spawn(entity));
            let rat = rats.next().copied();
            expect(rats.next().is_none(), "ambiguous-rat-at-spawn", RAT_SPAWN)?;
            rat
        }
    };
    Ok((rat, attempts))
}

async fn place_hunter(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    original: TilePos,
) -> TestResult {
    use sqlx::Connection as _;
    expect(
        original != STAGING_TILE
            && original.floor == STAGING_TILE.floor
            && world
                .base()
                .tile(STAGING_TILE.x, STAGING_TILE.y, STAGING_TILE.floor)
                .is_some_and(|tile| tile.walkable() && !tile.protection_zone())
            && world.enterable(STAGING_TILE),
        "placement-input",
        (original, STAGING_TILE),
    )?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let placement = sqlx::query(
        "UPDATE game_character_last_positions SET tile_x=$1, tile_y=$2, write_sequence=write_sequence+1
         WHERE character_id=encode($3,'hex')::uuid AND world_id=encode($4,'hex')::uuid
           AND tile_x=$5 AND tile_y=$6",
    )
    .bind(i32::from(STAGING_TILE.x))
    .bind(i32::from(STAGING_TILE.y))
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(original.x))
    .bind(i32::from(original.y))
    .execute(&mut database)
    .await?;
    expect(
        placement.rows_affected() == 1,
        "placement-write",
        placement.rows_affected(),
    )?;
    database.close().await?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=P22d.full from={original:?} to={STAGING_TILE:?}"
    ));
    Ok(())
}

async fn prepare_hunter(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    recording: oteryn_dev_client::WireRecording,
) -> TestResult<(DevClientSession, u64)> {
    character_prep::declare_seeded(
        "P22d.full",
        "sorcerer-level-150,authored-rat-road-placement",
        "the authored rat route and combat-lock wait exceed the ordinary character budget",
    );
    let mut client = connect_world(clients, 0xd5).await?;
    selected(&client)?;
    let old = client.join_snapshot().game_session_id;
    let original = tile(client.world_spatial().actor_position)?;
    request_fixture_control(
        uuid_text(old.as_bytes()),
        "--profile",
        "p22d-sorcerer".to_owned(),
    )
    .await?;
    evidence("FIXTURE row=P22d.full profile=p22d-sorcerer level=150 equipment=unchanged");
    setup_logout(&mut client).await?;
    drop(client);
    place_hunter(clients, world, original).await?;
    let mut fresh = connect_character_recording(clients, 0xd6, 1, Some(recording)).await?;
    let position = tile(fresh.world_spatial().actor_position)?;
    expect(position == STAGING_TILE, "seeded-placement", position)?;
    selected(&fresh)?;
    expect(
        fresh.join_snapshot().game_session_id != old,
        "seeded-relog",
        "reused-session",
    )?;
    let admission_sequence = fresh.last_server_sequence();
    let level = full_e2ef7::player_level(&mut fresh).await?;
    let vitals = fresh
        .actor_vitals()
        .ok_or("step=seeded-stats;observed=no-vitals")?;
    expect(
        level == 150 && vitals.max_health == 895 && vitals.max_mana == 4350,
        "seeded-stats",
        (level, vitals.max_health, vitals.max_mana),
    )?;
    Ok((fresh, admission_sequence))
}

async fn first_capacity(
    client: &mut DevClientSession,
    log: &std::path::Path,
    offset: u64,
    admission_sequence: u64,
) -> TestResult<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity> {
    use std::io::{BufRead, Read, Seek, SeekFrom};

    let session = u128::from_be_bytes(*client.join_snapshot().game_session_id.as_bytes());
    let prefix = format!("SEAM_EVIDENCE qualified_capacity session={session:032x} capacity=");
    let (capacity, sequence) = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let mut capacity = None;
            for event in client.take_events() {
                if let SessionEvent::InventoryCapacity(delta) = event {
                    expect(
                        capacity
                            .replace((delta.value, delta.server_sequence))
                            .is_none(),
                        "duplicate-initial-capacity",
                        delta.server_sequence,
                    )?;
                } else {
                    expect(
                        !tracker_event(&event),
                        "initial-capacity",
                        "unexpected tracker push",
                    )?;
                    check_collateral(&event, "initial-capacity")?;
                }
            }
            if let Some(capacity) = capacity {
                return Ok::<_, Box<dyn std::error::Error>>(capacity);
            }
            client.service_liveness(Duration::from_millis(250)).await?;
        }
    })
    .await
    .map_err(|_| {
        format!(
            "first-capacity publication deadline session={session:032x} server_sequence={}",
            client.last_server_sequence()
        )
    })??;
    let mut file = std::fs::File::open(log)?;
    file.seek(SeekFrom::Start(offset))?;
    for line in std::io::BufReader::new(file.take(512 * 1024)).lines() {
        let line = line?;
        if let Some(fields) = line.strip_prefix(&prefix) {
            let (maximum, carried) = fields
                .split_once(" carried=")
                .ok_or("invalid committed capacity receipt")?;
            let maximum = maximum.parse::<u64>()?;
            let carried = carried.parse::<u64>()?;
            let committed =
                oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity::from_carried(
                    maximum, carried,
                )
                .ok_or("invalid committed inventory capacity")?;
            let mut audit = harness_support::CapacityAssertions::new(
                client.selected_capabilities(),
                committed,
                carried,
                admission_sequence
                    .checked_add(1)
                    .ok_or("admission sequence overflow")?,
            )?;
            audit.observe_capacity(capacity, sequence, &mut None)?;
            return Ok(capacity);
        }
    }
    Err("missing committed capacity receipt".into())
}

fn comparable_inventory(
    client: &DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::item_view::CharacterInventory> {
    use oteryn_protocol_oteryn::item_view::ItemHandle;
    let mut inventory = client
        .inventory()
        .cloned()
        .ok_or("missing carried inventory")?;
    // Handles are allocated within a session. Compare durable item IDs separately.
    for item in inventory
        .main_backpack
        .iter_mut()
        .chain(inventory.entries.iter_mut())
        .chain(inventory.equipment.iter_mut().map(|slot| &mut slot.item))
    {
        item.handle = ItemHandle::MIN;
    }
    Ok(inventory)
}

// Include unopened nested containers, which have no client view to compare.
async fn durable_carried_items(clients: &SeamClients<'_>) -> TestResult<Vec<String>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows = sqlx::query_scalar(
        "WITH roots AS (
             SELECT item_instance_id, 9 AS slot FROM game_item_container_slots
             WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, slot FROM game_character_equipment_slots
             WHERE character_id=encode($1,'hex')::uuid
         )
         SELECT jsonb_build_array(root.slot, to_jsonb(edge), to_jsonb(item))::text
         FROM roots root
         CROSS JOIN LATERAL game_item_loop_subtree_edges(root.item_instance_id) edge
         JOIN game_item_instances item ON item.item_instance_id=edge.item_instance_id
         ORDER BY root.slot, edge.item_instance_id, edge.parent_item_instance_id
         LIMIT 502",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut database)
    .await?;
    expect(
        !rows.is_empty() && rows.len() < 502,
        "durable-carried-items",
        rows.len(),
    )?;
    Ok(rows)
}

fn melee_marker(target: oteryn_dev_client::EntityRef) -> String {
    let identity = u128::from_be_bytes(target.identity);
    format!(
        "SEAM_EVIDENCE qualified_melee target={identity:032x} generation={} server_ts_us=",
        target.generation
    )
}

fn melee_receipt(fields: &str) -> TestResult<(u64, u64, u64, u64, u128)> {
    let (time, fields) = fields
        .split_once(" damage=")
        .ok_or("missing melee damage")?;
    let (damage, health) = fields
        .split_once(" health=")
        .ok_or("missing melee health")?;
    let (health, source) = health
        .split_once(" session=")
        .ok_or("missing melee source")?;
    let source = u128::from_str_radix(source, 16)?;
    let (before, after) = health.split_once(':').ok_or("invalid melee health")?;
    let (time, damage, before, after) = (
        time.parse()?,
        damage.parse()?,
        before.parse::<u64>()?,
        after.parse()?,
    );
    expect(
        damage > 0 && before.checked_sub(after) == Some(damage),
        "melee-health-transition",
        (time, damage, before, after),
    )?;
    Ok((time, damage, before, after, source))
}

fn exact_cast_receipt(
    path: &std::path::Path,
    start: u64,
    marker: &str,
    spell: &crate::spell::SpellDefinition,
    key: harness_support::DamageKey,
) -> TestResult<(u64, u64, u32, u32)> {
    use std::io::{BufRead, Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    // Global Rat starts with 20 HP. Every exact-target committed melee
    // transition after binding and before cast execution must reconcile.
    let mut expected_hp = 20;
    let melee = melee_marker(key.target);
    let mut melee_time = None;
    let mut receipt = None;
    for line in std::io::BufReader::new(file.take(512 * 1024)).lines() {
        let line = line?;
        if receipt.is_none()
            && let Some(fields) = line.strip_prefix(&melee)
        {
            let (at, _, before, after, _) = melee_receipt(fields)?;
            expect(
                before == expected_hp && melee_time.is_none_or(|previous| at >= previous),
                "pre-cast-melee-chain",
                (expected_hp, before, after, at),
            )?;
            expected_hp = after;
            melee_time = Some(at);
        }
        let Some(fields) = line.strip_prefix(marker) else {
            continue;
        };
        let (prefix, deadlines) = fields
            .split_once(" deadlines=")
            .ok_or("missing exact cooldown deadlines")?;
        let (damage_fields, mana) = prefix
            .split_once(" mana=")
            .ok_or("missing exact mana receipt")?;
        let (damage_fields, health) = damage_fields
            .split_once(" health=")
            .ok_or("missing exact target health receipt")?;
        let (hp_before, hp_after) = health
            .split_once(':')
            .ok_or("malformed exact target health receipt")?;
        let hp_before = hp_before.parse::<u64>()?;
        let hp_after = hp_after.parse::<u64>()?;
        let (server_ts, applied) = damage_fields
            .strip_prefix("server_ts_us=")
            .and_then(|fields| fields.split_once(" damage="))
            .ok_or("missing exact cast timestamp or damage")?;
        let (mana_before, mana_after) =
            mana.split_once(':').ok_or("malformed exact mana receipt")?;
        let mana_before = mana_before.parse::<u32>()?;
        let mana_after = mana_after.parse::<u32>()?;
        let server_ts = server_ts.parse::<u64>()?;
        expect(
            melee_time.is_none_or(|at| at <= server_ts) && expected_hp > 0,
            "pre-cast-melee-before-command",
            (key, melee_time, server_ts, expected_hp),
        )?;
        evidence(&format!(
            "p22d reconciled pre-cast HP command={} hp={expected_hp}",
            key.command_id
        ));
        let expiry = server_ts
            .checked_add(2_000_000)
            .ok_or("cooldown timestamp overflow")?;
        let individual = format!("spell:{}={expiry}", spell.key);
        let [attack] = spell.groups.as_slice() else {
            return Err("Energy Strike must have one cooldown group".into());
        };
        let group = format!("group:{}={expiry}", attack.key);
        let entries = deadlines.split(',').collect::<Vec<_>>();
        let damage = applied.parse::<u64>()?;
        use harness_support::{DamageValue, ServerDamageEvidence, server_damage_oracle};
        server_damage_oracle(
            key,
            DamageValue::Hp {
                before: expected_hp,
                after: 0,
            },
            &[ServerDamageEvidence {
                key,
                value: DamageValue::Hp {
                    before: hp_before,
                    after: hp_after,
                },
            }],
        )?;
        expect(
            damage == expected_hp
                && mana_before.checked_sub(20) == Some(mana_after)
                && entries
                    .iter()
                    .filter(|&&entry| entry == individual.as_str())
                    .count()
                    == 1
                && entries
                    .iter()
                    .filter(|&&entry| entry == group.as_str())
                    .count()
                    == 1,
            "cast-damage-debit-and-cooldown-receipt",
            (expected_hp, expiry, fields),
        )?;
        expect(
            receipt
                .replace((server_ts, damage, mana_before, mana_after))
                .is_none(),
            "duplicate-cast-receipt",
            marker,
        )?;
    }
    receipt.ok_or_else(|| format!("step=cast-receipt;observed=missing-receipt;{marker}").into())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<Verdict> {
    let best = tr::COMMAND_TYPE_BESTIARY_TRACKER;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let capacity_log = std::path::PathBuf::from(required("NODE_BOOT_CAST_EVIDENCE_LOG")?);
    let capacity_start = std::fs::metadata(&capacity_log)?.len();
    let recording = oteryn_dev_client::WireRecording::default();
    let (mut client, admission_sequence) =
        prepare_hunter(clients, world, recording.clone()).await?;
    let initial_capacity = first_capacity(
        &mut client,
        &capacity_log,
        capacity_start,
        admission_sequence,
    )
    .await?;
    let initial_inventory = comparable_inventory(&client)?;
    let initial_containers = client.session_mut().container_views().cloned();
    let initial_carried = durable_carried_items(clients).await?;
    assert_tracker_db(clients, false, 0).await?;
    let initial = read(&mut client, best).await?;
    expect(
        initial
            .as_ref()
            .is_some_and(|list| !list.boss && list.entries.is_empty()),
        "tracker-pre-state",
        initial,
    )?;
    let (add_status, list, _, before_sequence, before_command) =
        call(&mut client, best, &change(tr::TrackerAction::Add, RAT)).await?;
    evidence(&format!(
        "p22d tracker-add command={before_command} server_sequence={before_sequence} status={add_status:?}"
    ));
    expect(add_status == CommandStatus::Accepted, "add", add_status)?;
    let before = rat_count(list.as_ref())?;
    check_fresh_rat_count(before)?;
    verdict::Harness::global().progress("p22d-zero-count");
    let before = 0;
    let expected = 1;
    let mut expected_tracker = list.ok_or("step=add;observed=missing-tracker")?;
    let [_] = expected_tracker.entries.as_slice() else {
        return Err("step=add;observed=unexpected-tracked-creatures".into());
    };
    let widget_read = read(&mut client, best).await?;
    expect(
        widget_read.as_ref() == Some(&expected_tracker),
        "open-widget-read",
        widget_read,
    )?;
    assert_tracker_db(clients, true, 0).await?;
    expected_tracker.entries[0].kill_count = expected;

    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    let prior_combat = client.session_mut().combat_state().copied();
    expect(
        prior_combat
            .is_some_and(|state| state.modes == FightModes::DEFAULT && state.target.is_none()),
        "combat-pre-state",
        prior_combat,
    )?;
    let mode = client.session_mut().set_fight_modes(&modes).await?;
    expect(
        mode.disposition == AttackIntentDisposition::Ok,
        "chase-mode",
        mode,
    )?;
    let cast_log = capacity_log.clone();
    let aggression_start = std::fs::metadata(&capacity_log)?.len();
    let target = walk_to_rat(&mut client, world, &metadata.spawns).await?;
    evidence(&format!(
        "p22d target={:?} position={:?}",
        target.entity, target.position
    ));
    let prior_corpses: std::collections::BTreeSet<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.iter())
        .filter(|entity| entity.kind == EntityKind::Corpse)
        .map(|entity| entity.entity)
        .collect();
    let mut last_target_position = target.position;
    let mut corpse = None;
    let mut exact_death_sequences = None;
    let mut corpse_enters = BTreeMap::new();
    let mut target_left = None;
    let mut death_actor = None;
    reject_tracker_pushes(&mut client, "tracker-before-target-selection")?;
    let attack = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    expect(
        attack.disposition == AttackIntentDisposition::Ok,
        "attack",
        attack.disposition,
    )?;

    // Attack returns at CommandResult. Assert the first subsequent combat publication,
    // including frames received in the same read batch, before sending the cast.
    let publication_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut observed = false;
        for event in client.take_events() {
            expect(
                !tracker_event(&event),
                "tracker-after-target-selection",
                &event,
            )?;
            check_collateral(&event, "tracker-after-target-selection")?;
            if let SessionEvent::ActorCombatState(delta) = event
                && delta.server_sequence > attack.result_server_sequence
                && !observed
            {
                expect(
                    delta.value.target == Some(target.entity) && delta.value.modes == modes,
                    "first-attack-target-publication",
                    (attack.result_server_sequence, &delta),
                )?;
                observed = true;
            }
        }
        let duplicates = client.session_mut().take_duplicate_outcomes();
        expect(
            duplicates.is_empty(),
            "attack-target-duplicate-outcome",
            duplicates,
        )?;
        if observed {
            break;
        }
        let remaining = publication_deadline.saturating_duration_since(tokio::time::Instant::now());
        expect(
            !remaining.is_zero(),
            "attack-target-publication-deadline",
            (
                attack.command_id,
                attack.result_server_sequence,
                client.last_server_sequence(),
            ),
        )?;
        client
            .service_liveness(remaining.min(Duration::from_millis(25)))
            .await?;
    }
    let combat = client.session_mut().combat_state().copied();
    expect(
        combat.is_some_and(|state| state.target == Some(target.entity) && state.modes == modes),
        "attack-target-state",
        combat,
    )?;
    let book = native_spell_book()?;
    let spell = client_spell_journey::spell_index(book, "exori vis")?;
    let definition = book
        .spoken("exori vis")
        .ok_or("Energy Strike missing")?
        .spell;
    reject_tracker_pushes(&mut client, "tracker-after-target-selection")?;
    use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;
    let observed_target = client
        .world_entities()
        .and_then(|view| view.get(&target.entity))
        .ok_or("step=target-before-cast;observed=rat-absent")?;
    let exact_rat_hp = |detail| -> TestResult<u64> {
        let (EntityDetail::Actor { health_percent, .. }
        | EntityDetail::ActorWithIcons { health_percent, .. }) = detail
        else {
            return Err("step=target-before-cast;observed=not-an-actor".into());
        };
        // Global Rat has 20 HP, so its wire health percent has an exact inverse.
        expect(
            health_percent != 0 && health_percent.is_multiple_of(5),
            "rat-health-before-cast",
            health_percent,
        )?;
        Ok(u64::from(health_percent / 5))
    };
    let mut last_visible_hp = exact_rat_hp(observed_target.detail)?;
    let mut hp_sequence = client.last_server_sequence();
    let cast = client
        .cast_spell(
            spell,
            oteryn_protocol_oteryn::actor_spell::SpellTarget::AttackTarget,
            true,
        )
        .await?;
    expect(
        cast.status == CommandStatus::Accepted
            && cast.disposition == oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::Cast
            && cast.actor_vitals_delta.is_some(),
        "energy-strike",
        &cast,
    )?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut refresh = None;
    while tokio::time::Instant::now() < deadline {
        for event in client.take_events() {
            check_collateral(&event, "tracker-during-hunt")?;
            if let SessionEvent::WorldSpatialEntities(delta) = &event {
                if let Some(live) = delta
                    .value
                    .update
                    .iter()
                    .chain(&delta.value.enter)
                    .find(|entity| entity.entity == target.entity)
                {
                    last_target_position = live.position;
                    if delta.server_sequence > hp_sequence
                        && delta.server_sequence < cast.result_server_sequence
                    {
                        last_visible_hp = exact_rat_hp(live.detail)?;
                        hp_sequence = delta.server_sequence;
                    }
                }
                if delta.value.leave.contains(&target.entity) {
                    target_left = Some(delta.server_sequence);
                }
                for dead in delta.value.enter.iter().filter(|entity| {
                    entity.kind == EntityKind::Corpse && !prior_corpses.contains(&entity.entity)
                }) {
                    corpse_enters.insert(dead.entity, (dead.position, delta.server_sequence));
                }
            }
            let SessionEvent::GatedSnapshotReplaced(delta) = event else {
                continue;
            };
            if delta.value.domain_id != tr::STATE_DOMAIN_CYCLOPEDIA_TRACKER {
                continue;
            }
            let (bestiary, _) = tr::decode_domain_snapshot(&delta.value.payload)
                .ok_or("step=live-refresh;observed=undecodable-domain")?;
            let count = rat_count(Some(&bestiary))?;
            expect(
                bestiary == expected_tracker,
                "live-refresh-count",
                (&expected_tracker, count, &bestiary),
            )?;
            evidence(&format!(
                "p22d live_tracker sequence={} revision={} before={before} after={expected}",
                delta.server_sequence, delta.new_revision,
            ));
            verdict::Harness::global().progress("p22d-live-tracker");
            check_refresh_order(
                cast.result_server_sequence,
                delta.server_sequence,
                refresh.is_some(),
            )?;
            let raw = client
                .session_mut()
                .raw_cyclopedia_tracker_delta()
                .filter(|raw| raw.server_sequence == delta.server_sequence)
                .ok_or("step=live-refresh;observed=missing-original-payload")?;
            expect(
                tr::decode_snapshot(&raw.payload).as_ref() == Some(&bestiary),
                "wire-tracker-refresh",
                delta.server_sequence,
            )?;
            refresh = Some((delta.server_sequence, raw.payload.clone()));
        }
        if let (Some(leave_sequence), Some((tracker_sequence, _))) = (target_left, &refresh) {
            let actor = match death_actor {
                Some(actor) => actor,
                None => {
                    let receipt = committed_hunt_death(
                        &mut client,
                        clients,
                        Some(clients.characters[1]),
                        RAT,
                        target.entity,
                        deadline,
                    )
                    .await?;
                    evidence(&format!(
                        "p22d death target={:?} server_ts_ms={}",
                        target.entity, receipt.committed_at_ms
                    ));
                    death_actor = Some(receipt.actor);
                    receipt.actor
                }
            };
            if let Some((&dead, &(_, sequence))) =
                corpse_enters.iter().find(|(entity, (position, _))| {
                    *position == last_target_position && corpse_for_target(Some(**entity), actor)
                })
            {
                evidence(&format!(
                    "p22d kill target={:?} corpse={dead:?} sequence={sequence}",
                    target.entity
                ));
                exact_death_sequences = Some((leave_sequence, sequence, *tracker_sequence));
                corpse = Some(dead);
                verdict::Harness::global().progress("p22d-kill");
                break;
            }
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let surviving_target = client
        .world_entities()
        .and_then(|entities| entities.get(&target.entity));
    expect(
        corpse.is_some(),
        "kill",
        (
            target.entity,
            last_target_position,
            surviving_target.map(|entity| entity.detail),
        ),
    )?;
    let bytes_hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let session = client.join_snapshot().game_session_id;
    let marker = format!(
        "SEAM_EVIDENCE qualified_cast session={} command={} target={} generation={} ",
        bytes_hex(session.as_bytes()),
        cast.command_id,
        bytes_hex(&target.entity.identity),
        target.entity.generation
    );
    evidence(&format!(
        "p22d pre-cast-hp command={} result_sequence={} hp_sequence={hp_sequence} hp={last_visible_hp}",
        cast.command_id, cast.result_server_sequence
    ));
    let (server_ts, damage, mana_before, mana_after) = exact_cast_receipt(
        &cast_log,
        aggression_start,
        &marker,
        definition,
        harness_support::DamageKey {
            target: target.entity,
            command_id: cast.command_id,
            server_sequence: cast.result_server_sequence,
        },
    )?;
    evidence(&format!(
        "p22d cast command={} sequence={} target={:?} damage={damage} mana={mana_before}->{mana_after} server_ts_us={server_ts} cooldown_us=2000000",
        cast.command_id, cast.result_server_sequence, target.entity
    ));
    let (after_sequence, _) = refresh.ok_or("confirmed-kill-without-domain-98-push")?;
    let (leave_sequence, corpse_sequence, tracker_sequence) =
        exact_death_sequences.ok_or("step=kill;observed=missing-death-sequences")?;
    check_death_precedes_refresh(leave_sequence, corpse_sequence, tracker_sequence)?;
    let live_wire = recording.take();
    let clear = client.session_mut().attack_target(None).await?;
    expect(
        clear.disposition == AttackIntentDisposition::Ok,
        "clear-target",
        clear,
    )?;
    let clear_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        reject_tracker_pushes(&mut client, "tracker-after-target-clear")?;
        let state = client.session_mut().combat_state().copied();
        if state.is_some_and(|state| state.target.is_none()) {
            break;
        }
        let remaining = clear_deadline.saturating_duration_since(tokio::time::Instant::now());
        expect(!remaining.is_zero(), "clear-target-state", state)?;
        client
            .service_liveness(remaining.min(Duration::from_millis(250)))
            .await?;
    }
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| is_logout_rest_tile(world, at))
        .ok_or("no route from the rat spawn to a protection zone")?;
    evidence(&format!(
        "p22d sanctuary-route from={from:?} steps={}",
        path.len()
    ));
    walk_path(&mut client, world, path, true).await?;
    let sanctuary = tile(client.world_spatial().actor_position)?;
    expect(
        is_logout_rest_tile(world, sanctuary),
        "post-combat-protection-zone",
        sanctuary,
    )?;
    // The wire does not expose each monster's chosen target. Require the
    // stronger condition that no live creature is visible from the safe tile.
    let visible_creatures: Vec<_> = client
        .world_entities()
        .ok_or("missing sanctuary creature view")?
        .iter()
        .filter(|entity| entity.kind == EntityKind::Creature)
        .map(|entity| entity.entity)
        .collect();
    expect(
        visible_creatures.is_empty(),
        "sanctuary-no-visible-attacker",
        visible_creatures,
    )?;
    evidence(&format!(
        "p22d sanctuary-clear idle_tile={sanctuary:?} sequence={}",
        client.last_server_sequence(),
    ));
    wait_combat_clear(&mut client, &cast_log, aggression_start, server_ts).await?;
    expect(
        tile(client.world_spatial().actor_position)? == sanctuary,
        "combat-lock-idle-tile",
        sanctuary,
    )?;
    reject_tracker_pushes(&mut client, "tracker-before-logout")?;
    let original_session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    reject_tracker_pushes(&mut client, "tracker-through-logout")?;

    let capacity_start = std::fs::metadata(&capacity_log)?.len();
    let relog_recording = oteryn_dev_client::WireRecording::default();
    let mut fresh =
        connect_character_recording(clients, 0xd7, 1, Some(relog_recording.clone())).await?;
    let relog_admission_sequence = fresh.last_server_sequence();
    let capacity = first_capacity(
        &mut fresh,
        &capacity_log,
        capacity_start,
        relog_admission_sequence,
    )
    .await?;
    expect(
        capacity == initial_capacity,
        "relog-capacity",
        (initial_capacity, capacity),
    )?;
    selected(&fresh)?;
    expect(
        fresh.join_snapshot().game_session_id != original_session,
        "relog",
        "reused-session",
    )?;
    expect(
        comparable_inventory(&fresh)? == initial_inventory,
        "relog-inventory",
        "inventory changed during tracker journey",
    )?;
    expect(
        fresh.session_mut().container_views() == initial_containers.as_ref(),
        "relog-containers",
        "container views changed during tracker journey",
    )?;
    expect(
        durable_carried_items(clients).await? == initial_carried,
        "relog-durable-carried-items",
        "equipment or nested inventory changed during tracker journey",
    )?;
    let relog_session = fresh.join_snapshot().game_session_id;
    let relog_sequence = fresh.last_server_sequence();
    let relog_payload = fresh
        .session_mut()
        .admission_snapshot(tr::STATE_DOMAIN_CYCLOPEDIA_TRACKER)
        .ok_or("step=relog;observed=missing-tracker-domain")?
        .payload
        .clone();
    let (relog_bestiary, _) = tr::decode_domain_snapshot(&relog_payload)
        .ok_or("step=relog;observed=malformed-tracker-domain")?;
    expect(
        relog_bestiary == expected_tracker,
        "relog-join-kill-count",
        relog_bestiary,
    )?;
    let list = read(&mut fresh, best).await?;
    let after = rat_count(list.as_ref())?;
    expect(
        list.as_ref() == Some(&expected_tracker),
        "durable-kill-count",
        (expected, after, list),
    )?;
    assert_tracker_db(clients, true, 1).await?;
    let relog_wire = relog_recording.take();
    verdict::Harness::global().progress("p22d-durable-count");
    let (status, list, _, _, _) =
        call(&mut fresh, best, &change(tr::TrackerAction::Remove, RAT)).await?;
    expect(
        status == CommandStatus::Accepted
            && list
                .as_ref()
                .is_some_and(|list| !list.boss && list.entries.is_empty()),
        "remove",
        (status, list),
    )?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    reject_tracker_pushes(&mut fresh, "tracker-through-fresh-logout")?;
    assert_tracker_db(clients, false, 1).await?;
    let capture = std::path::PathBuf::from(required("P22D_CAPTURE_DIR")?);
    let tapes = [
        ("live-server.bin", live_wire.server.as_slice()),
        ("live-client.bin", live_wire.client.as_slice()),
        ("relog-server.bin", relog_wire.server.as_slice()),
        ("relog-client.bin", relog_wire.client.as_slice()),
        ("character.bin", clients.characters[1].as_slice()),
    ];
    use sha2::{Digest, Sha256};
    let mut seal = Sha256::new();
    for (_, bytes) in tapes {
        seal.update((bytes.len() as u64).to_le_bytes());
        seal.update(bytes);
    }
    let seal: String = seal
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let binding = format!(
        "{}:{before_sequence}:{after_sequence}:{before}:{expected}:{}:{relog_sequence}:{seal}",
        uuid_text(original_session.as_bytes()),
        uuid_text(relog_session.as_bytes())
    );
    for (name, bytes) in tapes.into_iter().chain([("binding", binding.as_bytes())]) {
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(capture.join(name))?
            .write_all(bytes)?;
    }
    Ok(("CAPTURED", binding))
}

async fn assert_tracker_db(clients: &SeamClients<'_>, tracked: bool, kills: i64) -> TestResult {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[1].as_slice();
    let entries: Vec<String> = sqlx::query_scalar(
        "SELECT creature_key FROM game_character_cyclopedia_tracker
         WHERE character_id=encode($1,'hex')::uuid AND tracker_kind=1 ORDER BY creature_key",
    )
    .bind(character)
    .fetch_all(&mut db)
    .await?;
    let count: Option<i64> = sqlx::query_scalar(
        "SELECT kill_count FROM game_character_bestiary_progress
         WHERE character_id=encode($1,'hex')::uuid AND race_key=$2",
    )
    .bind(character)
    .bind(RAT)
    .fetch_optional(&mut db)
    .await?;
    let expected = if tracked { &[RAT][..] } else { &[] };
    expect(
        entries == expected && count.unwrap_or(0) == kills,
        "durable-tracker-state",
        (entries, count, tracked, kills),
    )
}

async fn wait_combat_clear(
    client: &mut DevClientSession,
    log: &std::path::Path,
    offset: u64,
    cast_at: u64,
) -> TestResult {
    use std::io::{BufRead, Seek, SeekFrom};

    // Global Logout Block lasts 60 seconds after the last aggression.
    const LOCK_US: u64 = 60_000_000;
    const SAMPLE_US: u64 = 1_000_000;
    let session = u128::from_be_bytes(*client.join_snapshot().game_session_id.as_bytes());
    let aggression_prefix =
        format!("SEAM_EVIDENCE qualified_aggression session={session:032x} at_us=");
    let sample_prefix = format!("SEAM_EVIDENCE qualified_combat session={session:032x} at_us=");
    let mut file = std::fs::File::open(log)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut lock = None;
    let mut log = std::io::BufReader::new(file);
    let publication_prefix = format!(
        "SEAM_EVIDENCE qualified_combat_published session={session:032x} in_fight=false server_sequence="
    );
    let mut unlocked_at = None;
    let mut published_sequence = None;
    let mut line = String::new();
    let mut next_line = offset;
    let mut last_sample = None;
    let mut wall_sample = None;
    let mut anchored_expiry = None;
    let mut deadline = tokio::time::Instant::now() + Duration::from_micros(LOCK_US + SAMPLE_US);

    loop {
        line.clear();
        while log.read_line(&mut line)? != 0 {
            if !line.ends_with('\n') {
                log.seek(SeekFrom::Start(next_line))?;
                break;
            }
            next_line += line.len() as u64;
            if let Some(fields) = line.trim_end().strip_prefix(&aggression_prefix) {
                let (at, fields) = fields
                    .split_once(" duration_us=")
                    .ok_or("malformed lock application")?;
                let (duration, expiry) = fields
                    .split_once(" expiry_us=")
                    .ok_or("missing server lock expiry")?;
                let (at, duration, expiry) = (
                    at.parse::<u64>()?,
                    duration.parse::<u64>()?,
                    expiry.parse::<u64>()?,
                );
                expect(
                    duration == LOCK_US && at.checked_add(LOCK_US) == Some(expiry),
                    "combat-lock-server-duration",
                    (at, duration, expiry),
                )?;
                if lock.is_none_or(|(previous, _)| at > previous) {
                    lock = Some((at, expiry));
                    unlocked_at = None;
                    published_sequence = None;
                    evidence(&format!(
                        "p22d qualified-aggression session={session:032x} applied_us={at} expiry_us={expiry}"
                    ));
                }
            }
            if let Some(fields) = line.trim_end().strip_prefix(&sample_prefix) {
                let (at, fields) = fields
                    .split_once(" in_fight=")
                    .ok_or("malformed combat sample")?;
                let (locked, sampled_unix) = fields
                    .split_once(" unix_us=")
                    .ok_or("missing combat wall timestamp")?;
                let (at, locked, sampled_unix) = (
                    at.parse::<u64>()?,
                    locked.parse::<bool>()?,
                    sampled_unix.parse::<u64>()?,
                );
                wall_sample = Some((at, sampled_unix));
                if let Some((applied, expiry)) = lock
                    && at >= cast_at
                    && at >= applied
                    && unlocked_at.is_none()
                {
                    last_sample = Some(at);
                    let cutoff = expiry
                        .checked_add(SAMPLE_US)
                        .ok_or("combat cutoff overflow")?;
                    evidence(&format!(
                        "p22d combat server_ts_us={at} last_aggression_us={applied} expiry_us={expiry} cutoff_us={cutoff} in_fight={locked}"
                    ));
                    expect(
                        at <= cutoff,
                        "combat-lock-deadline",
                        (at, applied, expiry, locked),
                    )?;
                    if !locked {
                        expect(at >= expiry, "premature-combat-unlock", (at, expiry))?;
                        unlocked_at = Some((at, sampled_unix));
                    } else {
                        expect(
                            at < expiry,
                            "server-combat-lock-outlived-expiry",
                            (at, applied, expiry),
                        )?;
                    }
                }
            }
            if let Some((_, expiry)) = lock
                && let Some((sample_at, sample_unix)) = unlocked_at
                && let Some(fields) = line.trim_end().strip_prefix(&publication_prefix)
            {
                let (sequence, unix) = fields
                    .split_once(" unix_us=")
                    .ok_or("missing combat publication timestamp")?;
                let unix = unix.parse::<u64>()?;
                if let Some(delay) = unix.checked_sub(sample_unix) {
                    let published_at = sample_at
                        .checked_add(delay)
                        .ok_or("combat publication time overflow")?;
                    let sequence = sequence.parse::<u64>()?;
                    evidence(&format!(
                        "p22d combat-clear-published session={session:032x} expiry_us={expiry} sample_us={sample_at} publication_us={published_at} server_sequence={sequence}"
                    ));
                    expect(
                        published_at <= expiry + SAMPLE_US,
                        "combat-clear-publication-deadline",
                        (expiry, sample_at, published_at, sequence),
                    )?;
                    published_sequence = Some(sequence);
                }
            }
            line.clear();
        }
        if let Some((_, expiry)) = lock
            && anchored_expiry != Some(expiry)
            && let Some((at, sampled_unix)) = wall_sample
        {
            let cutoff = expiry
                .checked_add(SAMPLE_US)
                .ok_or("combat cutoff overflow")?;
            let unix_cutoff = sampled_unix
                .checked_add_signed(i64::try_from(i128::from(cutoff) - i128::from(at))?)
                .ok_or("combat wall cutoff overflow")?;
            let now_unix = u64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_micros(),
            )?;
            deadline = tokio::time::Instant::now()
                + Duration::from_micros(unix_cutoff.saturating_sub(now_unix));
            verdict::Harness::global().bounded_wait(deadline, "p22d-combat-lock-expiry");
            anchored_expiry = Some(expiry);
        }
        if published_sequence.is_some_and(|sequence| client.last_server_sequence() >= sequence)
            && client
                .session_mut()
                .combat_state()
                .is_some_and(|state| !state.in_fight && state.target.is_none())
        {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            let unix_us = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_micros();
            evidence(&format!(
                "p22d combat watchdog fired session={session:032x} unix_us={unix_us} last_server_sample_us={last_sample:?} lock={lock:?} client_sequence={}",
                client.last_server_sequence()
            ));
            return Err("combat-lock sample transport deadline".into());
        }
        client
            .service_liveness(remaining.min(Duration::from_micros(SAMPLE_US)))
            .await?;
        reject_tracker_pushes(client, "tracker-during-combat-lock")?;
    }
}

type Verdict = (&'static str, String);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(360), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok((status, detail))) => (status, token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=P22d.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

/// One evidence token: no whitespace, bounded length.
fn token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:/=<>,;".contains(character) {
                character
            } else {
                '-'
            }
        })
        .take(240)
        .collect()
}

fn expect(ok: bool, step: &str, observed: impl std::fmt::Debug) -> TestResult {
    if ok {
        Ok(())
    } else {
        Err(format!("step={step};observed={observed:?}").into())
    }
}

async fn setup_logout(
    client: &mut DevClientSession,
) -> TestResult<Vec<oteryn_dev_client::LogoutOutcome>> {
    use oteryn_protocol_oteryn::logout::LogoutResult;
    use std::io::{BufRead, Read, Seek, SeekFrom};
    const MAX_ATTEMPTS: usize = 3;
    let log = std::path::PathBuf::from(required("NODE_BOOT_CAST_EVIDENCE_LOG")?);
    let id = client.join_snapshot().game_session_id;
    let session = u128::from_be_bytes(*id.as_bytes());
    let position = client.world_spatial().actor_position;
    let inventory = comparable_inventory(client)?;
    let mut attempts = Vec::new();

    for attempt in 1..=MAX_ATTEMPTS {
        let offset = std::fs::metadata(&log)?.len();
        let next_command = client.session_mut().next_command_id();
        let reply = client.session_mut().logout().await?;
        expect(
            reply.command_id == next_command
                && attempts
                    .last()
                    .is_none_or(|previous: &oteryn_dev_client::LogoutOutcome| {
                        previous.command_id < reply.command_id
                    }),
            "setup-logout-new-command-id",
            &reply,
        )?;
        attempts.push(reply);
        if reply.status != CommandStatus::Rejected || reply.result != Some(LogoutResult::Busy) {
            verify_logout(client, &log, offset, &reply).await?;
            return Ok(attempts);
        }

        evidence(&format!(
            "p22d setup logout refusal session={session:032x} attempt={attempt} reply={reply:?}"
        ));
        let mut file = std::fs::File::open(&log)?;
        file.seek(SeekFrom::Start(offset))?;
        let prefix = format!(
            "SEAM_EVIDENCE qualified_logout_reply session={session:032x} command={} reply=Busy server_ts_ms=",
            reply.command_id
        );
        let mut timestamp = None;
        for line in std::io::BufReader::new(file.take(512 * 1024)).lines() {
            if let Some(ts) = line?.strip_prefix(&prefix) {
                expect(
                    timestamp.replace(ts.parse::<u64>()?).is_none(),
                    "duplicate-setup-logout-receipt",
                    &reply,
                )?;
            }
        }
        let timestamp = timestamp.ok_or("missing setup logout Busy timestamp")?;
        expect(
            attempt < MAX_ATTEMPTS,
            "setup-logout-busy-exhausted",
            &attempts,
        )?;
        expect(
            client.join_snapshot().game_session_id == id
                && client.world_spatial().actor_position == position
                && comparable_inventory(client)? == inventory,
            "setup-logout-busy-state",
            &reply,
        )?;
        evidence(&format!(
            "p22d Retry substep=setup-logout command={} server_sequence={} server_ts_ms={timestamp}",
            reply.command_id, reply.result_server_sequence
        ));
        client.service_liveness(Duration::from_millis(250)).await?;
    }
    Err("setup logout did not complete".into())
}

async fn verify_logout(
    client: &mut DevClientSession,
    log: &std::path::Path,
    offset: u64,
    reply: &oteryn_dev_client::LogoutOutcome,
) -> TestResult {
    let session = u128::from_be_bytes(*client.join_snapshot().game_session_id.as_bytes());
    evidence(&format!(
        "p22d logout session={session:032x} reply={reply:?}"
    ));

    expect(
        reply.status == CommandStatus::Accepted
            && reply.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted),
        "logout",
        &reply,
    )?;
    client.session_mut().drain_through_logout(reply).await?;
    use std::io::{BufRead, Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(log)?;
    file.seek(SeekFrom::Start(offset))?;
    let marker = format!(
        "SEAM_EVIDENCE qualified_logout session={session:032x} command={} release=committed-before-reply",
        reply.command_id
    );
    let mut receipts = 0;
    for line in std::io::BufReader::new(file.take(512 * 1024)).lines() {
        if line? == marker {
            receipts += 1;
        }
    }
    expect(receipts == 1, "logout-release-before-reply", receipts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_rat_cannot_mask_a_conflicting_count() {
        let rat = tr::TrackerEntry {
            creature_key: RAT.into(),
            kill_count: 1,
            thresholds: [5, 25, 100],
            completed: false,
        };
        let mut list = tr::TrackerSnapshot {
            boss: false,
            entries: vec![rat.clone()],
        };
        assert!(matches!(rat_count(Some(&list)), Ok(Some(1))));
        list.entries.push(tr::TrackerEntry {
            kill_count: 2,
            ..rat
        });
        assert!(rat_count(Some(&list)).is_err());
    }

    #[test]
    fn nearby_rat_cannot_substitute_for_the_planned_spawn() -> TestResult {
        use oteryn_dev_client::{EntityDetail, EntityRef};
        use oteryn_protocol_oteryn::{
            entity_names::EntityDisplayName, world_spatial::ActorPosition,
        };
        let mut rat = oteryn_dev_client::WorldSpatialEntity {
            motion: None,
            display_name: Some(EntityDisplayName::new("Rat").map_err(|_| "Rat display name")?),
            kind: EntityKind::Creature,
            entity: EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            position: ActorPosition {
                x: i32::from(RAT_SPAWN.x),
                y: i32::from(RAT_SPAWN.y),
                floor: 7,
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::West,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        assert!(matches_rat_spawn(&rat));
        rat.position.y += 1;
        assert!(!matches_rat_spawn(&rat));
        Ok(())
    }

    #[test]
    fn another_creatures_corpse_cannot_confirm_the_rat_kill() -> TestResult {
        use crate::foundation::{
            ActorLocalGeneration, ActorLocalId, ActorRef, ExactActorRef, ScopeOwnershipGeneration,
        };
        let id = v7(1, 1);
        let world = WorldId::decode(&id)?;
        let channel = ChannelId::decode(&id)?;
        let scope = ScopeOwnershipGeneration::new(1).map_err(|_| "scope generation")?;
        let actor = |slot| {
            ExactActorRef(ActorRef::from_owner_parts(
                world,
                channel,
                scope,
                ActorLocalId(slot),
                ActorLocalGeneration(1),
            ))
        };
        let target = actor(1);
        let corpse = |source: ExactActorRef| oteryn_dev_client::EntityRef {
            identity: source.corpse_identity(),
            generation: 0,
        };
        assert!(corpse_for_target(Some(corpse(target)), target));
        assert!(!corpse_for_target(Some(corpse(actor(2))), target));
        assert!(!corpse_for_target(None, target));
        Ok(())
    }

    #[test]
    fn selection_and_later_overwrite_cannot_supply_the_kill_refresh() {
        assert!(check_refresh_order(20, 19, false).is_err());
        assert!(check_refresh_order(20, 20, false).is_err());
        assert!(check_refresh_order(20, 21, false).is_ok());
        assert!(check_refresh_order(20, 22, true).is_err());
    }

    #[test]
    fn fresh_rat_count_rejects_missing_or_inflated_baseline() {
        assert!(check_fresh_rat_count(None).is_err());
        assert!(check_fresh_rat_count(Some(4)).is_err());
        assert!(check_fresh_rat_count(Some(0)).is_ok());
    }

    #[test]
    fn tracker_increment_requires_both_exact_death_frames_first() {
        assert!(check_death_precedes_refresh(21, 23, 22).is_err());
        assert!(check_death_precedes_refresh(23, 21, 22).is_err());
        assert!(check_death_precedes_refresh(21, 23, 23).is_err());
        assert!(check_death_precedes_refresh(21, 23, 24).is_ok());
    }

    #[test]
    fn token_has_no_whitespace_and_is_bounded() {
        let value = token(&format!("step=a b\tc\n{}", "x".repeat(400)));
        assert!(!value.contains(char::is_whitespace));
        assert!(value.len() <= 240);
        assert!(value.starts_with("step=a-b-c-"));
    }
}
