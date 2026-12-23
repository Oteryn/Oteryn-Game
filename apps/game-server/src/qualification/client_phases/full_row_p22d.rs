//! P22d (live tracker refresh on kill progress):
//! 1. Admit the node-boot character, track a race and note its kill count.
//! 2. Walk to a compiled spawn of that race, kill one creature and wait for the live frames.
//! 3. Verify the pushed tracker update and read the same kill count after logout and relog.
//!
//! Capacity, the cast's damage and cooldown, and the combat lock are proved from the
//! client's own frames: the server writes no log receipts for them.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, SessionEvent};
use oteryn_protocol_oteryn::analyser::{AnalyserFact, AnalyserImpact};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightModes};
use oteryn_protocol_oteryn::damage_element::DamageElement;
use oteryn_protocol_oteryn::presentation::ActorCooldownKind;
use oteryn_protocol_oteryn::{CommandStatus, cyclopedia_tracker as tr};

const RAT: &str = "oteryn:creature.rat";
// Global classifies the common Rat as Trivial.
// https://tibia.fandom.com/wiki/Rat
// https://tibia.fandom.com/wiki/Bestiary/Difficulties
const RAT_THRESHOLDS: [u32; 3] = [10, 100, 250];

fn expected_rat_tracker(kill_count: u32) -> tr::TrackerSnapshot {
    tr::TrackerSnapshot {
        boss: false,
        entries: vec![tr::TrackerEntry {
            creature_key: RAT.to_owned(),
            kill_count,
            thresholds: RAT_THRESHOLDS,
            completed: false,
        }],
    }
}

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
// The staging tile is still within reach of the authored wolf spawns.
const REST_TILE: TilePos = TilePos {
    x: 32463,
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

/// The setup logout: the p22d-sorcerer profile itself mints the standard gear and raises the
/// level, so backpack and capacity pushes are its own effect. Nothing else may follow it.
fn reject_setup_pushes(client: &mut DevClientSession, phase: &str) -> TestResult {
    for event in client.take_events() {
        expect(!tracker_event(&event), phase, "unexpected tracker push")?;
        if !matches!(
            event,
            SessionEvent::Inventory(_) | SessionEvent::InventoryCapacity(_)
        ) {
            check_collateral(&event, phase)?;
        }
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

async fn walk_path(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: Vec<StepDirection>,
    returning: bool,
) -> TestResult<(
    Option<oteryn_dev_client::WorldSpatialEntity>,
    Vec<oteryn_dev_client::StepOutcome>,
)> {
    let mut target = None;
    let mut attempts = Vec::new();
    let route_started = std::time::Instant::now();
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
        let outcome = client.step_retrying(direction).await?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
        {
            evidence(&format!("p22d movement refusal receipt={outcome:?}"));
            if outcome.disposition == StepDisposition::Blocked {
                let view = client.world_entities().ok_or("missing blocker view")?;
                let mut occupants = view.iter().filter_map(|entity| {
                    (matches!(
                        entity.kind,
                        EntityKind::Creature | EntityKind::Player | EntityKind::Npc
                    ) && tile(entity.position).ok() == Some(expected))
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
                return Err(format!(
                    "step=route-blocked;tile={expected:?};occupant={blocker:?};receipt={outcome:?}"
                )
                .into());
            }
            return Err(format!("step=route-refused;tile={expected:?};receipt={outcome:?}").into());
        }
        expect(
            outcome.world_spatial_delta.is_some()
                && tile(client.world_spatial().actor_position)? == expected,
            "walk",
            (expected, &outcome),
        )?;
        if returning {
            route_wait_ms += u64::from(outcome.step_wait_ms);
            let confirmed = attempts.len() + 1;
            let elapsed = route_started.elapsed().as_secs_f64();
            evidence(&format!(
                "p22d route-step from={before:?} to={expected:?} direction={direction:?} command={} server_sequence={} server_step_wait_ms={} confirmed_steps={confirmed} elapsed_s={elapsed:.3} cumulative_server_wait_ms={route_wait_ms}",
                outcome.command_id, outcome.result_server_sequence, outcome.step_wait_ms,
            ));
        }
        let step_wait_ms = outcome.step_wait_ms;
        attempts.push(outcome);
        verdict::Harness::global().progress("p22d-verified-step");
        client
            .service_liveness(Duration::from_millis(u64::from(step_wait_ms)))
            .await?;
        reject_tracker_pushes(client, "tracker-during-walk")?;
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
    recording: oteryn_dev_client::WireCapture,
) -> TestResult<(DevClientSession, u64)> {
    character_prep::declare_seeded(
        "P22d.full",
        "sorcerer-level-150,authored-rat-road-placement",
        "the authored rat route and combat-lock wait exceed the ordinary character budget",
    );
    let mut client =
        connect_world_with_capability(clients, 0xd5, tr::CAPABILITY_CYCLOPEDIA_TRACKER_V1).await?;
    let admission_sequence = client.last_server_sequence();
    first_capacity(&mut client, admission_sequence).await?;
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
    harness_support::asserted_logout(&mut client, clients.url).await?;
    reject_setup_pushes(&mut client, "tracker-through-setup-logout")?;
    drop(client);
    place_hunter(clients, world, original).await?;
    let mut fresh = connect_character_observed(clients, 0xd6, 1, Some(recording)).await?;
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
    admission_sequence: u64,
) -> TestResult<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity> {
    let session = u128::from_be_bytes(*client.join_snapshot().game_session_id.as_bytes());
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
    expect(
        sequence > admission_sequence
            && capacity.capacity > 0
            && capacity.free <= capacity.capacity,
        "first-capacity",
        (capacity, sequence, admission_sequence),
    )?;
    Ok(capacity)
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

/// The cast's cooldown frame carries the spell and its one group, each at the
/// authored two seconds less at most the observed request time.
fn check_cast_cooldown(
    cooldowns: &oteryn_protocol_oteryn::presentation::ActorCooldowns,
    snapshot: bool,
    expected: [(oteryn_protocol_oteryn::presentation::ActorCooldownKind, u32); 2],
    elapsed_ms: u64,
) -> TestResult {
    const COOLDOWN_MS: u64 = 2_000;
    let minimum = COOLDOWN_MS.saturating_sub(elapsed_ms).max(1);
    for (kind, id) in expected {
        let remaining = cooldowns
            .entries
            .iter()
            .find(|entry| entry.kind == kind && entry.id == id)
            .map_or(0, |entry| {
                entry.expires_at_ms.saturating_sub(cooldowns.server_now_ms)
            });
        expect(
            (minimum..=COOLDOWN_MS + u64::from(snapshot)).contains(&remaining),
            "cast-cooldown",
            (kind, id, remaining, elapsed_ms),
        )?;
    }
    Ok(())
}

/// The character's own committed damage, in analyser order.
fn record_dealt(event: &SessionEvent, dealt: &mut Vec<(DamageElement, u64)>) {
    let mut record = |fact: &AnalyserFact| {
        if let AnalyserFact::Impact(AnalyserImpact::Damage { value, element }) = fact {
            dealt.push((*element, u64::from(value.get())));
        }
    };
    match event {
        SessionEvent::AnalyserFacts(delta) => delta.value.iter().for_each(&mut record),
        SessionEvent::AnalyserAttributedFacts(delta) => {
            delta.value.iter().for_each(|entry| record(&entry.fact));
        }
        _ => {}
    }
}

/// Global Rat has 20 HP. Unarmed melee hits and exactly one Energy Strike must
/// account for all of it, the cast being the killing hit.
fn check_cast_damage(dealt: &[(DamageElement, u64)], visible_hp: u64) -> TestResult<u64> {
    let (last, melee) = dealt
        .split_last()
        .ok_or("step=cast-damage;observed=no-analyser-damage")?;
    expect(
        last.0 == DamageElement::Energy
            && last.1 > 0
            && last.1 <= visible_hp
            && melee
                .iter()
                .all(|(element, _)| *element == DamageElement::Physical)
            && dealt.iter().map(|(_, value)| value).sum::<u64>() == 20,
        "cast-damage",
        (dealt, visible_hp),
    )?;
    Ok(last.1)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<Verdict> {
    // Its own untouched character: the build changes and the row needs no earlier kills.
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_P22D_ACCOUNT").await?;
    let (accounts, characters) = identity.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let recording = oteryn_dev_client::WireCapture::default();
    let (mut client, admission_sequence) =
        prepare_hunter(clients, world, recording.clone()).await?;
    let hunted = tracked_hunt(
        clients,
        world,
        &metadata.spawns,
        &mut client,
        admission_sequence,
        recording,
    )
    .await;
    full_row_p05::leave_hunt_on_error(&mut client, world, hunted).await
}

async fn tracked_hunt(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    client: &mut DevClientSession,
    admission_sequence: u64,
    recording: oteryn_dev_client::WireCapture,
) -> TestResult<Verdict> {
    let best = tr::COMMAND_TYPE_BESTIARY_TRACKER;
    let initial_capacity = first_capacity(client, admission_sequence).await?;
    let initial_inventory = comparable_inventory(client)?;
    let initial_containers = client.session_mut().container_views().cloned();
    let initial_carried = durable_carried_items(clients).await?;
    assert_tracker_db(clients, false, 0).await?;
    let initial = read(client, best).await?;
    expect(
        initial
            .as_ref()
            .is_some_and(|list| !list.boss && list.entries.is_empty()),
        "tracker-pre-state",
        initial,
    )?;
    let (add_status, list, _, before_sequence, before_command) =
        call(client, best, &change(tr::TrackerAction::Add, RAT)).await?;
    evidence(&format!(
        "p22d tracker-add command={before_command} server_sequence={before_sequence} status={add_status:?}"
    ));
    expect(add_status == CommandStatus::Accepted, "add", add_status)?;
    let before = rat_count(list.as_ref())?;
    check_fresh_rat_count(before)?;
    verdict::Harness::global().progress("p22d-zero-count");
    let before = 0;
    let expected = 1;
    let expected_before = expected_rat_tracker(before);
    expect(
        list.as_ref() == Some(&expected_before),
        "add-exact-rat-tracker",
        (&expected_before, list),
    )?;
    let widget_read = read(client, best).await?;
    expect(
        widget_read.as_ref() == Some(&expected_before),
        "open-widget-read",
        widget_read,
    )?;
    assert_tracker_db(clients, true, 0).await?;
    let expected_tracker = expected_rat_tracker(expected);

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
    let target = walk_to_rat(client, world, spawns).await?;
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
    reject_tracker_pushes(client, "tracker-before-target-selection")?;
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
    let mut dealt = Vec::new();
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
            record_dealt(&event, &mut dealt);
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
    for event in client.take_events() {
        expect(
            !tracker_event(&event),
            "tracker-after-target-selection",
            &event,
        )?;
        check_collateral(&event, "tracker-after-target-selection")?;
        record_dealt(&event, &mut dealt);
    }
    let duplicates = client.session_mut().take_duplicate_outcomes();
    expect(
        duplicates.is_empty(),
        "tracker-after-target-selection",
        duplicates,
    )?;
    let attack_group = match definition.groups.as_slice() {
        [group] => group,
        _ => return Err("Energy Strike must have one cooldown group".into()),
    };
    let authored: serde_json::Value = serde_json::from_slice(&std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/content-schema/spell-authoring/cooldown-groups.json"),
    )?)?;
    let group_ordinal = authored
        .get("groups")
        .and_then(serde_json::Value::as_array)
        .and_then(|groups| {
            groups.iter().position(|value| {
                value.get("key").and_then(serde_json::Value::as_str)
                    == Some(attack_group.key.as_str())
            })
        })
        .and_then(|index| u32::try_from(index + 1).ok())
        .ok_or("Energy Strike cooldown group ordinal absent")?;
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
    let mana_before = client
        .actor_vitals()
        .ok_or("step=energy-strike;observed=no-vitals")?
        .mana;
    let mut cooldown_frame = None;
    let cast_sent = std::time::Instant::now();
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
    let cast_elapsed_ms = u64::try_from(cast_sent.elapsed().as_micros().div_ceil(1000))?;
    let mana_after = cast
        .actor_vitals_delta
        .as_ref()
        .ok_or("step=energy-strike;observed=no-vitals-delta")?
        .value
        .mana;
    expect(
        mana_before.checked_sub(20) == Some(mana_after),
        "cast-mana-debit",
        (mana_before, mana_after),
    )?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut refresh = None;
    let mut kill_seen = None;
    while tokio::time::Instant::now() < deadline {
        for event in client.take_events() {
            check_collateral(&event, "tracker-during-hunt")?;
            record_dealt(&event, &mut dealt);
            if let SessionEvent::ActorCooldowns(delta) = &event
                && cooldown_frame.is_none()
                && delta
                    .value
                    .entries
                    .iter()
                    .any(|entry| entry.kind == ActorCooldownKind::Spell && entry.id == spell.get())
            {
                cooldown_frame = Some((delta.value.value.clone(), delta.value.snapshot));
            }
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
        if dealt.iter().map(|(_, value)| value).sum::<u64>() >= 20
            && let (Some(leave_sequence), Some((tracker_sequence, _))) = (target_left, &refresh)
        {
            let actor = match death_actor {
                Some(actor) => actor,
                None => {
                    let receipt = committed_hunt_death(
                        client,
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
                kill_seen = Some(tokio::time::Instant::now());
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
    let damage = check_cast_damage(&dealt, last_visible_hp)?;
    let (cooldowns, snapshot) =
        cooldown_frame.ok_or("step=cast-cooldown;observed=no-cooldown-frame")?;
    check_cast_cooldown(
        &cooldowns,
        snapshot,
        [
            (ActorCooldownKind::Spell, spell.get()),
            (ActorCooldownKind::Group, group_ordinal),
        ],
        cast_elapsed_ms,
    )?;
    let kill_seen = kill_seen.ok_or("step=kill;observed=missing-death-time")?;
    evidence(&format!(
        "p22d cast command={} sequence={} target={:?} damage={damage} mana={mana_before}->{mana_after} hp_sequence={hp_sequence} hp={last_visible_hp}",
        cast.command_id, cast.result_server_sequence, target.entity
    ));
    let (after_sequence, _) = refresh.ok_or("confirmed-kill-without-domain-98-push")?;
    let (leave_sequence, corpse_sequence, tracker_sequence) =
        exact_death_sequences.ok_or("step=kill;observed=missing-death-sequences")?;
    check_death_precedes_refresh(leave_sequence, corpse_sequence, tracker_sequence)?;
    let live_wire = recording.take().await?;
    let clear = client.session_mut().attack_target(None).await?;
    expect(
        clear.disposition == AttackIntentDisposition::Ok,
        "clear-target",
        clear,
    )?;
    let clear_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        reject_tracker_pushes(client, "tracker-after-target-clear")?;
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
    let path = route(world, from, |at| at == REST_TILE)
        .ok_or("no return route from the rat spawn to the west road rest tile")?;
    evidence(&format!(
        "p22d return-route from={from:?} to={REST_TILE:?} steps={}",
        path.len()
    ));
    walk_path(client, world, path, true).await?;
    let rest_tile = tile(client.world_spatial().actor_position)?;
    expect(rest_tile == REST_TILE, "post-combat-rest-tile", rest_tile)?;
    // Require a creature-free view before measuring the idle combat expiry.
    let visible_creatures: Vec<_> = client
        .world_entities()
        .ok_or("missing rest-tile creature view")?
        .iter()
        .filter(|entity| entity.kind == EntityKind::Creature)
        .map(|entity| entity.entity)
        .collect();
    expect(
        visible_creatures.is_empty(),
        "rest-tile-no-visible-attacker",
        visible_creatures,
    )?;
    evidence(&format!(
        "p22d rest-tile-clear idle_tile={rest_tile:?} sequence={}",
        client.last_server_sequence(),
    ));
    wait_combat_clear(client, tokio::time::Instant::from_std(cast_sent), kill_seen).await?;
    expect(
        tile(client.world_spatial().actor_position)? == rest_tile,
        "combat-lock-idle-tile",
        rest_tile,
    )?;
    reject_tracker_pushes(client, "tracker-before-logout")?;
    let original_session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(client, clients.url).await?;
    reject_tracker_pushes(client, "tracker-through-logout")?;

    let relog_recording = oteryn_dev_client::WireCapture::default();
    let mut fresh =
        connect_character_observed(clients, 0xd7, 1, Some(relog_recording.clone())).await?;
    let relog_admission_sequence = fresh.last_server_sequence();
    let capacity = first_capacity(&mut fresh, relog_admission_sequence).await?;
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
    let relog_wire = relog_recording.take().await?;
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
    // Only the outer P22d replay runner sets a capture directory; node boot's own runner
    // judges the server journey above.
    let Some(capture) = std::env::var_os("P22D_CAPTURE_DIR").map(std::path::PathBuf::from) else {
        return Ok(("PASS", binding));
    };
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

/// The Logout Block seen by the client: still held until sixty seconds after the
/// cast was sent, and cleared within one second of sixty seconds after the kill.
async fn wait_combat_clear(
    client: &mut DevClientSession,
    cast_sent: tokio::time::Instant,
    kill_seen: tokio::time::Instant,
) -> TestResult {
    // Global Logout Block lasts 60 seconds after the last aggression.
    const LOCK: Duration = Duration::from_secs(60);
    const SAMPLE: Duration = Duration::from_secs(1);
    let deadline = kill_seen + LOCK + SAMPLE;
    verdict::Harness::global().bounded_wait(deadline, "p22d-combat-lock-expiry");
    loop {
        let state = client.session_mut().combat_state().copied();
        let now = tokio::time::Instant::now();
        if state.is_some_and(|state| !state.in_fight && state.target.is_none()) {
            expect(
                now >= cast_sent + LOCK,
                "premature-combat-unlock",
                now.saturating_duration_since(cast_sent),
            )?;
            evidence(&format!(
                "p22d combat-clear after_cast_ms={} server_sequence={}",
                now.saturating_duration_since(cast_sent).as_millis(),
                client.last_server_sequence()
            ));
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(now);
        expect(!remaining.is_zero(), "combat-lock-deadline", state)?;
        client
            .service_liveness(remaining.min(Duration::from_millis(250)))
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
