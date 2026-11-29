//! Live assertions for SCENARIO_MATRIX C13 (summons and owner end-of-life).
//!
//! An owner summons a Rat while a second character observes. The observer's session applies the
//! server's WORLD_SPATIAL_ENTITIES deltas: the one that brings the summon in, and the one that
//! takes it out again when the owner logs out. The live journey checks both applied deltas.
//! The consumer is `crates/session/src/domain_dispatch.rs::Session::apply_domain_delta`
//! (domain 1/type 2), which calls `crates/session/src/entities.rs::WorldEntities::after` and is
//! exposed by `Session::world_entities`.

use super::harness_support;
use super::*;
use oteryn_dev_client::ChatDisposition;
use oteryn_dev_client::{EntityKind, EntityRef, SessionEvent, WorldSpatialEntitiesDelta};
use oteryn_protocol_oteryn::appearance::{
    CAPABILITY_APPEARANCE_V1, CAPABILITY_FORGE_CREATURE_V1, Look,
};

const FIELD_CAPABILITIES: &[u32] = &[
    6,
    286,
    CAPABILITY_APPEARANCE_V1,
    CAPABILITY_FORGE_CREATURE_V1,
];
// CipSoft Rat entry: https://web.archive.org/web/20260105073058/https://www.tibia.com/library/?subtopic=creatures&race=rat
const RAT_SUMMON_MANA: u32 = 200;
// The Global Rat article omits its outfit ID. Crystal 201189f8,
// data-global/monster/mammals/rat.lua:7, records the regular Rat outfit.
const RAT_LOOK: Look = Look::Outfit {
    look_type: 21,
    colours: [0; 4],
    addons: 0,
};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(capture(clients)))
            .await;
    match result.unwrap_or_else(|_| Err("C13.client journey timeout".into())) {
        Ok(()) => evidence(
            "e2e_all scenario=C13.client status=PASS evidence=live-rat-before-logout-exact-removal-no-corpse-named-replay",
        ),
        Err(error) => evidence(&format!(
            "e2e_all scenario=C13.client status=FAIL evidence={error}"
        )),
    }
}

fn is_rat(entity: &oteryn_dev_client::WorldSpatialEntity) -> bool {
    entity.kind == EntityKind::Creature
        && entity
            .display_name
            .as_ref()
            .is_some_and(|name| name.as_str() == Ok("Rat"))
}

fn check_fresh_entity(
    entity: &oteryn_dev_client::WorldSpatialEntity,
    rat_identity: [u8; 16],
) -> TestResult {
    if entity.entity.identity == rat_identity
        || is_rat(entity)
        || (entity.kind == EntityKind::Creature && entity.display_name.is_none())
        || matches!(entity.kind, EntityKind::Corpse | EntityKind::GroundItem)
    {
        return Err(format!("C13 unexpected entity after relog: {entity:?}").into());
    }
    Ok(())
}

fn check_fresh_appearances(
    appearances: &[oteryn_dev_client::native_session::VisibleAppearance],
) -> TestResult {
    if appearances.iter().any(|entry| {
        entry.entity.kind == EntityKind::Creature && entry.look.as_ref() == Some(&RAT_LOOK)
    }) {
        return Err("C13 relog restored a creature with the Rat outfit".into());
    }
    Ok(())
}

// CipSoft spring patch notes: https://web.archive.org/web/20120405152738/http://www.tibia.com:80/news/?subtopic=newsarchive&id=2019
fn reject_collateral(event: &SessionEvent) -> TestResult {
    match event {
        SessionEvent::GatedSnapshotReplaced(snapshot) if snapshot.value.domain_id == 1 => {
            return Err("C13 unexpected world replacement snapshot".into());
        }
        SessionEvent::WorldSpatialEntities(delta) => {
            for entry in delta.value.enter.iter().chain(&delta.value.update) {
                if matches!(entry.kind, EntityKind::Corpse | EntityKind::GroundItem) {
                    return Err(format!("C13 unexpected ground object: {entry:?}").into());
                }
            }
        }
        SessionEvent::WorldObjectOverlay(_) | SessionEvent::WorldObjectOverlaySnapshot(_) => {
            return Err(format!("C13 unexpected object overlay publication: {event:?}").into());
        }
        _ => {}
    }
    if matches!(
        event,
        SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::AchievementEarned(_)
            | SessionEvent::InventoryCapacity(_)
    ) {
        return Err(format!("C13.client unexpected collateral event: {event:?}").into());
    }
    Ok(())
}

fn check_fresh_events(events: Vec<SessionEvent>, rat_identity: [u8; 16]) -> TestResult {
    for event in events {
        if !matches!(event, SessionEvent::InventoryCapacity(_)) {
            reject_collateral(&event)?;
        }
        if let SessionEvent::WorldSpatialEntities(delta) = event {
            validate_observer_delta(&delta.value, Transition::Stable)?;
            for entity in &delta.value.update {
                check_fresh_entity(entity, rat_identity)?;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Transition {
    Summon(EntityRef),
    OwnerEnd { caster: EntityRef, rat: EntityRef },
    FreshCaster(EntityRef),
    Stable,
}

/// Each identity change needs a command that explains it. Validate every
/// delta, including a separate publication on either side of the expected one.
fn validate_observer_delta(
    delta: &WorldSpatialEntitiesDelta,
    transition: Transition,
) -> TestResult<bool> {
    if delta.enter.is_empty() && delta.leave.is_empty() {
        return Ok(false);
    }
    let permitted = match transition {
        Transition::Summon(rat) => {
            matches!(delta.enter.as_slice(), [entry] if entry.entity == rat && is_rat(entry))
                && delta.leave.is_empty()
        }
        Transition::OwnerEnd { caster, rat } => {
            delta.enter.is_empty()
                && delta.leave.len() == 2
                && delta.leave.contains(&caster)
                && delta.leave.contains(&rat)
        }
        Transition::FreshCaster(caster) => {
            (matches!(delta.enter.as_slice(), [entry]
                if entry.entity == caster && entry.kind == EntityKind::Player)
                && delta.leave.is_empty())
                || (delta.enter.is_empty() && delta.leave == [caster])
        }
        Transition::Stable => false,
    };
    if !permitted {
        return Err(format!(
            "C13 unexpected observer identity change: enter={:?} leave={:?}",
            delta.enter, delta.leave
        )
        .into());
    }
    Ok(true)
}

fn observer_events(
    events: Vec<SessionEvent>,
    transition: Transition,
) -> TestResult<Option<oteryn_dev_client::AppliedDelta<WorldSpatialEntitiesDelta>>> {
    let mut matched = None;
    let mut fresh_entered = false;
    let mut fresh_left = false;
    for event in events {
        reject_collateral(&event)?;
        match event {
            SessionEvent::WorldSpatialEntities(delta) => {
                let phase =
                    if matched.is_some() && !matches!(transition, Transition::FreshCaster(_)) {
                        Transition::Stable
                    } else {
                        transition
                    };
                if validate_observer_delta(&delta.value, phase)? {
                    if matches!(phase, Transition::FreshCaster(_)) {
                        if delta.value.leave.is_empty() && !fresh_entered {
                            fresh_entered = true;
                        } else if !delta.value.leave.is_empty() && fresh_entered && !fresh_left {
                            fresh_left = true;
                        } else {
                            return Err("C13 unexpected repeated fresh caster transition".into());
                        }
                    }
                    matched = Some(delta);
                }
            }
            _ => {}
        }
    }
    Ok(matched)
}

async fn next_delta(
    observer: &mut oteryn_dev_client::DevClientSession,
    what: &str,
    transition: Transition,
) -> TestResult<oteryn_dev_client::AppliedDelta<WorldSpatialEntitiesDelta>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(delta) = observer_events(observer.take_events(), transition)? {
            return Ok(delta);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("C13.client observer never applied {what}").into());
        }
        observer.service_liveness(Duration::from_millis(25)).await?;
    }
}

fn require_visible_pair(
    entities: Option<&oteryn_dev_client::WorldEntities>,
    caster: EntityRef,
    rat: EntityRef,
) -> TestResult {
    let entities = entities.ok_or("C13 pre-logout observer entity store absent")?;
    if entities
        .get(&caster)
        .is_none_or(|entry| entry.kind != EntityKind::Player)
        || entities.get(&rat).is_none_or(|entry| !is_rat(entry))
    {
        return Err("C13 caster and Rat must both remain visible before logout".into());
    }
    Ok(())
}

/// LOOK revalidates the exact entity against the live world, even when a
/// premature removal has not been published to this observer yet.
async fn require_live_rat<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut oteryn_dev_client::native_session::Session<S>,
    rat: EntityRef,
) -> TestResult {
    use oteryn_dev_client::client_runtime::world_interaction::{Target, item_look, look_payload};
    let reply = session
        .gated_command(28, 30, &look_payload(&Target::Creature(rat))?)
        .await?;
    let result = item_look::decode_item_look_result_for(
        &reply.payload,
        item_look::ItemLookSelection { extended: true },
    );
    if reply.status != CommandStatus::Accepted
        || !matches!(result, Ok(item_look::ItemLookResult::Text(ref text)) if text == "You see a rat.")
    {
        return Err(format!("C13 pre-logout LOOK did not resolve the live Rat: {reply:?}").into());
    }
    Ok(())
}

async fn walk_once(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult<Vec<ReplayStep>> {
    let mut steps = Vec::with_capacity(path.len());
    let mut ready = tokio::time::Instant::now();
    for &direction in path {
        tokio::time::sleep_until(ready).await;
        let before = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, before, direction).ok_or("C13.client invalid planned step")?;
        let marker = client.session_mut().frame_marker();
        let reply = harness_support::route_step(client, direction, before, expected).await?;
        steps.push(ReplayStep {
            direction: direction as u8,
            marker,
        });
        ready = tokio::time::Instant::now() + Duration::from_millis(u64::from(reply.step_wait_ms));
    }
    Ok(steps)
}

type Custody = Vec<(String, String, i64, String, String, bool)>;

async fn committed_custody(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Custody> {
    const MAX_CUSTODY: usize = 64;
    let custody: Custody = sqlx::query_as(
        "WITH RECURSIVE locations(id, path, carried, starter_pouch) AS (
           SELECT item_instance_id, 'backpack'::text, true, false
             FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, 'equipment/' || slot, true, false
             FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT p.item_instance_id, 'inbox/' || p.ordinal, false,
                  i.definition_production_key='oteryn:item.tibia.i23721'
             FROM game_item_character_inbox_locations p JOIN game_item_instances i USING (item_instance_id)
             WHERE p.character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT e.item_instance_id, l.path || '/' || e.placement_ordinal,
                  l.carried OR l.starter_pouch, false
             FROM locations l
             JOIN (SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                     FROM game_item_container_entries
                   UNION ALL
                   SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                     FROM game_item_nested_entries) e
               ON e.parent_item_instance_id=l.id
         )
         SELECT i.item_instance_id::text, i.definition_production_key, i.quantity,
                l.path, i.state_revision::text, l.carried
         FROM locations l JOIN game_item_instances i ON i.item_instance_id=l.id
         WHERE i.lifecycle=1 ORDER BY i.item_instance_id LIMIT $2",
    )
    .bind(character.as_slice())
    .bind(i64::try_from(MAX_CUSTODY + 1)?)
    .fetch_all(db)
    .await?;
    if custody.len() > MAX_CUSTODY {
        return Err("C13 custody exceeded the complete snapshot bound".into());
    }
    Ok(custody)
}

async fn committed_baseline(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
    client: &oteryn_dev_client::DevClientSession,
    expected_level: i64,
) -> TestResult<(harness_support::CapacityAssertions, Custody)> {
    let (vocation, level): (String, i64) = sqlx::query_as(
        "SELECT b.vocation, p.level FROM game_character_build_state b
         JOIN game_character_progression_state p USING (character_id)
         WHERE b.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut *db)
    .await?;
    if vocation != "sorcerer" || level != expected_level {
        return Err(format!("C13 committed admission build {vocation} level={level}, expected sorcerer level={expected_level}").into());
    }
    let custody = committed_custody(db, character).await?;
    // Newhaven sorcerer kit: Crystal 201189f8 data-global/lib/others/newhaven.lua,
    // plus the starter backpack, rope and shovel. Weights in centi-oz from the
    // Tibia Fandom item infoboxes, including Gold_Coin (15.12, 0.01 oz).
    const KIT: [(u32, i64, u64); 15] = [
        (266, 2, 270),
        (268, 10, 270),
        (2854, 1, 1800),
        (3003, 1, 1800),
        (3031, 50, 1),
        (3355, 1, 2200),
        (3457, 1, 3500),
        (3552, 1, 900),
        (3559, 1, 1800),
        (3561, 1, 2400),
        (3578, 1, 520),
        (21348, 1, 1500),
        (21351, 1, 210),
        (21400, 1, 1400),
        (34017, 1, 500),
    ];
    let mut actual = custody
        .iter()
        .filter(|(_, _, _, _, _, carried)| *carried)
        .map(|(_, key, count, _, _, _)| (key.clone(), *count))
        .collect::<Vec<_>>();
    let mut expected = KIT
        .iter()
        .map(|(id, count, _)| (format!("oteryn:item.tibia.i{id}"), *count))
        .collect::<Vec<_>>();
    actual.sort_unstable();
    expected.sort_unstable();
    if actual != expected {
        return Err(format!("C13 unexpected committed admission kit: {actual:?}").into());
    }
    let carried = KIT
        .iter()
        .map(|(_, count, unit)| count.unsigned_abs() * unit)
        .sum();
    // Global Newhaven baseline as recorded in ITEM-LOOP-1 (D1199), and
    // https://tibia.fandom.com/wiki/Formulae (10 oz for each sorcerer level).
    let capacity = 59_000 + 1_000 * u64::try_from(level)?;
    let first_sequence = client
        .last_server_sequence()
        .checked_add(1)
        .ok_or("C13 capacity sequence overflow")?;
    evidence(&format!(
        "C13_CAPACITY_BASELINE session={:?} level={level} coins=50 capacity={capacity} carried={carried} first_sequence={first_sequence}",
        client.join_snapshot().game_session_id
    ));
    Ok((
        harness_support::capacity_baseline(
            client.selected_capabilities(),
            capacity,
            carried,
            first_sequence,
        )?,
        custody,
    ))
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let parent = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C13 capture directory required")?;
    let dir = std::path::Path::new(&parent).join("c13");
    std::fs::create_dir(&dir)?;

    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    const CASTER_LEVEL: u32 = 200;
    const SEED_REASON: &str = "Ordinary leveling exceeds the client capture budget";
    character_prep::declare_seeded("C13.client", "level-200 sorcerer", SEED_REASON);
    let owner_identity =
        character_prep::dedicated_character(clients, "NODE_BOOT_F5_C13_ACCOUNT").await?;
    let owner_clients = owner_identity.clients(clients);
    let mut seed = connect_character(&owner_clients, 0x2d, 0).await?;
    let seed_session = seed.join_snapshot().game_session_id;
    evidence(&format!(
        "FIXTURE row=C13.client profile=f5-c13 vocation=sorcerer level={CASTER_LEVEL} session={seed_session:?}"
    ));
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(seed_session.as_bytes()),
        "--profile",
        "f5-c13".into(),
    )
    .await?;
    harness_support::asserted_logout(&mut seed, clients.url).await?;
    drop(seed);
    let owner_capture = oteryn_dev_client::WireCaptureHandle::default();
    let mut owner =
        connect_character_captured(&owner_clients, 0x2d, 0, Some(&owner_capture)).await?;
    let owner_session = owner.join_snapshot().game_session_id;
    if owner_session == seed_session {
        return Err("C13.client seed logout did not end the session".into());
    }
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (owner_capacity, owner_custody) = committed_baseline(
        &mut db,
        &owner_clients.characters[0],
        &owner,
        i64::from(CASTER_LEVEL),
    )
    .await?;
    let stats_marker = owner.session_mut().frame_marker();
    let level = full_e2ef7::player_level(&mut owner).await?;
    if level != CASTER_LEVEL {
        return Err(
            format!("C13.client caster preparation level={level} expected={CASTER_LEVEL}").into(),
        );
    }
    let observer_capture = oteryn_dev_client::WireCaptureHandle::default();
    let mut observer =
        connect_character_captured(clients, 0x2e, 0, Some(&observer_capture)).await?;
    let (observer_capacity, observer_custody) =
        committed_baseline(&mut db, &clients.characters[0], &observer, 1).await?;
    if !FIELD_CAPABILITIES
        .iter()
        .all(|capability| observer.selected_capabilities().contains(capability))
    {
        return Err("C13.client observer lacks entity or creature appearance capabilities".into());
    }
    let from = tile(owner.world_spatial().actor_position)?;
    let path = route(world, from, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|entry| !entry.protection_zone())
    })
    .ok_or("C13.client has no route outside protection zone")?;
    let owner_path = walk_once(&mut owner, world, &path).await?;
    let spot = tile(owner.world_spatial().actor_position)?;
    let near = |at: TilePos| {
        at != spot
            && at.floor == spot.floor
            && at.x.abs_diff(spot.x).max(at.y.abs_diff(spot.y)) <= 2
    };
    let approach = route(world, tile(observer.world_spatial().actor_position)?, near)
        .ok_or("C13.client observer has no route next to the owner")?;
    let observer_path = walk_once(&mut observer, world, &approach).await?;
    owner.take_events();
    observer
        .service_liveness(Duration::from_millis(100))
        .await?;
    observer.take_events();

    let owner_store = owner
        .world_entities()
        .ok_or("C13.client caster store absent")?;
    let owner_entity = owner_store
        .iter()
        .find(|entity| {
            entity.kind == EntityKind::Player
                && &entity.entity.identity == owner_store.own_identity()
        })
        .ok_or("C13.client caster not present in own entity store")?
        .entity;
    let before = observer
        .world_entities()
        .ok_or("C13.client observer store absent")?;
    if before
        .get(&owner_entity)
        .is_none_or(|entity| entity.kind != EntityKind::Player)
    {
        return Err("C13.client observer does not see the caster incarnation".into());
    }
    let baseline_entities: Vec<_> = before.iter().copied().collect();
    let observer_inventory = observer
        .inventory()
        .cloned()
        .ok_or("observer inventory absent")?;
    if baseline_entities.iter().any(is_rat) {
        return Err("C13.client observer already sees a Rat before casting".into());
    }
    let inventory_before = owner
        .inventory()
        .cloned()
        .ok_or("caster inventory absent")?;
    let vitals_before = *owner
        .actor_vitals()
        .ok_or("C13.client caster vitals absent")?;
    let mana_before = vitals_before.mana;
    let expected_mana = mana_before
        .checked_sub(RAT_SUMMON_MANA)
        .ok_or("C13.client caster lacks 200 mana")?;
    let mut expected_vitals = vitals_before;
    expected_vitals.mana = expected_mana;
    let observer_cast_marker = observer.session_mut().frame_marker();
    let cast_marker = owner.session_mut().frame_marker();
    let reply = owner.chat(&summon_control()?).await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != ChatDisposition::Ok
        || reply.wait_seconds != 0
    {
        return Err(format!("C13.client summon refused: {reply:?}").into());
    }
    let receipt: (Vec<u8>, String, i64, i64, i64) = sqlx::query_as(
        "SELECT uuid_send(d.actor_placement_identity), d.actor_local_generation::text,
                (convert_from(r.cost, 'UTF8')::jsonb->>'mana_before')::bigint,
                (convert_from(r.cost, 'UTF8')::jsonb->>'mana_after')::bigint,
                d.actor_local_id
         FROM game_spell_direct_companion_acquisition_receipts d
         JOIN game_spell_item_receipts r USING (transaction_id)
         WHERE d.master_game_session_id = $1::uuid
           AND r.game_session_id = d.master_game_session_id
           AND r.command_id = $2::text::numeric
           AND d.master_placement_identity = encode($3, 'hex')::uuid
           AND d.master_character_id = $4::uuid
           AND d.master_actor_local_generation = $5::text::numeric
           AND d.creature_key = 'oteryn:creature.rat'
           AND d.source_kind = 1
           AND r.character_id = $4::uuid",
    )
    .bind(uuid_text(owner_session.as_bytes()))
    .bind(reply.command_id.to_string())
    .bind(owner_entity.identity.as_slice())
    .bind(uuid_text(&owner_clients.characters[0]))
    .bind(owner_entity.generation.to_string())
    .fetch_one(&mut db)
    .await?;
    let rat = EntityRef {
        identity: receipt.0.as_slice().try_into()?,
        generation: receipt.1.parse()?,
    };
    evidence(&format!(
        "C13_SUMMON command_id={} server_sequence={} caster={owner_entity:?} rat={rat:?}",
        reply.command_id, reply.result_server_sequence
    ));
    let spawn = next_delta(
        &mut observer,
        "the summon enter delta",
        Transition::Summon(rat),
    )
    .await?;
    let spawn_sequence = spawn.server_sequence;
    let spawn = spawn.value;
    let [entered] = spawn.enter.as_slice() else {
        return Err("C13.client summon enter includes unrelated entities".into());
    };
    if rat.generation == 0
        || !is_rat(entered)
        || !spawn.leave.is_empty()
        || spawn.update.iter().any(|updated| {
            !baseline_entities
                .iter()
                .any(|entity| entity.entity == updated.entity)
        })
    {
        return Err("C13.client spawn delta is not an isolated summon enter".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mana_sequence = loop {
        let events = owner.take_events();
        for event in &events {
            reject_collateral(event)?;
        }
        let mut vitals = events.iter().filter_map(|event| match event {
            SessionEvent::ActorVitals(delta) => Some(delta),
            _ => None,
        });
        if let Some(delta) = vitals.next() {
            if vitals.next().is_some()
                || delta.value != expected_vitals
                || reply.result_server_sequence.checked_add(1) != Some(delta.server_sequence)
            {
                return Err("C13.client unexpected vitals publication after cast".into());
            }
            break delta.server_sequence;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C13.client missing cast mana publication".into());
        }
        owner.service_liveness(Duration::from_millis(25)).await?;
    };
    if owner.actor_vitals() != Some(&expected_vitals) {
        return Err("C13.client cast did not debit exactly 200 mana".into());
    }

    let unlock_deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while owner
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.in_fight)
    {
        if tokio::time::Instant::now() >= unlock_deadline {
            return Err("C13.client combat lock did not clear before asserted logout".into());
        }
        owner.service_liveness(Duration::from_millis(25)).await?;
        observer.service_liveness(Duration::from_millis(25)).await?;
        observer_events(observer.take_events(), Transition::Stable)?;
    }
    observer
        .service_liveness(Duration::from_millis(100))
        .await?;
    observer_events(observer.take_events(), Transition::Stable)?;
    require_visible_pair(observer.world_entities(), owner_entity, rat)?;
    let look_marker = observer.session_mut().frame_marker();
    require_live_rat(observer.session_mut(), rat).await?;
    observer_events(observer.take_events(), Transition::Stable)?;
    require_visible_pair(observer.world_entities(), owner_entity, rat)?;
    let observer_before_owner_logout = observer.session_mut().frame_marker();
    let owner_logout_marker = owner.session_mut().frame_marker();
    harness_support::asserted_logout(&mut owner, clients.url).await?;
    for event in owner.take_events() {
        reject_collateral(&event)?;
        if matches!(event, SessionEvent::ActorVitals(_)) {
            return Err("C13.client extra vitals publication before logout reply".into());
        }
    }
    if owner.inventory() != Some(&inventory_before) {
        return Err("C13.client inventory changed before logout".into());
    }
    drop(owner);
    let saved_mana: Option<i32> = sqlx::query_scalar(
        "SELECT mana FROM game_character_last_positions WHERE character_id = $1::uuid",
    )
    .bind(uuid_text(&owner_clients.characters[0]))
    .fetch_one(&mut db)
    .await?;
    if saved_mana != Some(i32::try_from(expected_mana)?) {
        return Err(format!(
            "C13.client committed logout mana={saved_mana:?} expected={expected_mana}"
        )
        .into());
    }
    let ended = next_delta(
        &mut observer,
        "the owner-end leave delta",
        Transition::OwnerEnd {
            caster: owner_entity,
            rat,
        },
    )
    .await?;
    let ended_sequence = ended.server_sequence;
    let ended = ended.value;
    if ended.leave.len() != 2
        || !ended.leave.contains(&owner_entity)
        || !ended.enter.is_empty()
        || ended.update.iter().any(|updated| {
            !baseline_entities
                .iter()
                .any(|entity| entity.entity == updated.entity)
        })
    {
        return Err("C13.client owner-end delta is not isolated from other changes".into());
    }
    if observer.world_entities().is_none_or(|entities| {
        entities.get(&rat).is_some()
            || entities.get(&owner_entity).is_some()
            || entities.iter().any(is_rat)
    }) {
        return Err("C13.client observer did not remove the exact caster and Rat".into());
    }
    let fresh_capture = oteryn_dev_client::WireCaptureHandle::default();
    let mut fresh =
        connect_character_captured(&owner_clients, 0x2d, 0, Some(&fresh_capture)).await?;
    let (fresh_capacity, fresh_custody) = committed_baseline(
        &mut db,
        &owner_clients.characters[0],
        &fresh,
        i64::from(CASTER_LEVEL),
    )
    .await?;
    if fresh_custody != owner_custody {
        return Err("C13 durable caster custody changed through relog".into());
    }
    if fresh.inventory() != Some(&inventory_before)
        || fresh.join_snapshot().game_session_id == owner_session
        || fresh.actor_vitals() != Some(&expected_vitals)
    {
        return Err(
            "C13.client relog changed inventory, reused the session, or lost the mana debit".into(),
        );
    }
    for entity in fresh
        .world_entities()
        .ok_or("C13 fresh entity store absent")?
        .iter()
    {
        check_fresh_entity(entity, rat.identity)?;
    }

    check_fresh_appearances(&fresh.session_mut().visible_appearances())?;

    if (receipt.2, receipt.3) != (i64::from(mana_before), i64::from(expected_mana)) {
        return Err("C13.client durable cast receipt disagrees with the exact mana debit".into());
    }

    let fresh_entities = fresh
        .world_entities()
        .ok_or("C13 fresh entity store absent")?;
    let fresh_caster = fresh_entities
        .iter()
        .find(|entity| {
            entity.kind == EntityKind::Player
                && &entity.entity.identity == fresh_entities.own_identity()
        })
        .ok_or("C13 fresh caster absent from its own entity store")?
        .entity;
    let fresh_logout_marker = fresh.session_mut().frame_marker();
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    check_fresh_events(fresh.take_events(), rat.identity)?;
    let observer_logout_marker = observer.session_mut().frame_marker();
    harness_support::asserted_logout(&mut observer, clients.url).await?;
    observer_events(
        observer.take_events(),
        Transition::FreshCaster(fresh_caster),
    )?;
    if observer.inventory() != Some(&observer_inventory) {
        return Err("C13 client observer inventory changed through logout".into());
    }
    drop(observer);
    let wire = observer_capture.finish()?;
    let observer = ObserverReplay {
        server: wire.server,
        commands: wire.client_commands,
        character: clients.characters[0],
        path: observer_path,
        rat: (rat.identity, rat.generation),
        caster: (owner_entity.identity, owner_entity.generation),
        observer_cast_marker,
        entered: spawn_sequence,
        look_marker,
        before_owner_logout: observer_before_owner_logout,
        ended: ended_sequence,
        fresh_caster: (fresh_caster.identity, fresh_caster.generation),
        logout_marker: observer_logout_marker,
    };
    let wire = owner_capture.finish()?;
    let owner = OwnerReplay {
        server: wire.server,
        commands: wire.client_commands,
        character: owner_clients.characters[0],
        path: owner_path,
        stats_marker,
        cast_marker,
        mana_sequence,
        cast_command: reply.command_id,
        logout_marker: owner_logout_marker,
    };
    drop(fresh);
    let fresh_wire = fresh_capture.finish()?;
    // A wire omission cannot hide a durable corpse or loot mint for this exact summon.
    let minted: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM game_item_mint_reservations
            WHERE death_world_id = $1::uuid AND death_channel_id = $2::uuid
              AND death_scope_ownership_generation = $3::text::numeric
              AND death_actor_local_id = $4 AND death_actor_local_generation = $5::text::numeric
            UNION ALL
            SELECT 1 FROM game_item_mint_receipts
            WHERE death_world_id = $1::uuid AND death_channel_id = $2::uuid
              AND death_scope_ownership_generation = $3::text::numeric
              AND death_actor_local_id = $4 AND death_actor_local_generation = $5::text::numeric
         )",
    )
    .bind(uuid_text(&clients.world))
    .bind(uuid_text(&clients.channel))
    .bind(clients.scope_generation.to_string())
    .bind(receipt.4)
    .bind(rat.generation.to_string())
    .fetch_one(&mut db)
    .await?;
    if minted {
        return Err("C13 Rat removal caused a durable corpse or loot mint".into());
    }
    if committed_custody(&mut db, &clients.characters[0]).await? != observer_custody {
        return Err("C13 durable observer custody changed through logout".into());
    }
    owner_capacity
        .verify_transcript(&owner.server)
        .await
        .map_err(|error| format!("C13 caster session={owner_session:?}: {error}"))?;
    observer_capacity
        .verify_transcript(&observer.server)
        .await
        .map_err(|error| format!("C13 observer: {error}"))?;
    fresh_capacity
        .verify_transcript(&fresh_wire.server)
        .await
        .map_err(|error| format!("C13 fresh caster: {error}"))?;
    tokio::task::spawn_blocking(move || {
        let fresh = FreshReplay {
            server: fresh_wire.server,
            commands: fresh_wire.client_commands,
            expected_mana,
            rat_identity: rat.identity,
            logout_marker: fresh_logout_marker,
        };
        run_named_replay(&dir, (owner, observer, fresh)).map_err(|error| error.to_string())
    })
    .await??;
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ObserverReplay {
    server: Vec<u8>,
    commands: Vec<u8>,
    character: [u8; 16],
    path: Vec<ReplayStep>,
    rat: ([u8; 16], u64),
    caster: ([u8; 16], u64),
    observer_cast_marker: (u64, u64),
    entered: u64,
    look_marker: (u64, u64),
    before_owner_logout: (u64, u64),
    ended: u64,
    fresh_caster: ([u8; 16], u64),
    logout_marker: (u64, u64),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct FreshReplay {
    server: Vec<u8>,
    commands: Vec<u8>,
    expected_mana: u32,
    rat_identity: [u8; 16],
    logout_marker: (u64, u64),
}

fn run_named_replay(
    dir: &std::path::Path,
    record: (OwnerReplay, ObserverReplay, FreshReplay),
) -> TestResult {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let test = module_path!()
        .split_once("::")
        .ok_or("C13 replay module path missing")?
        .1
        .to_owned()
        + "::c13_client_replays_original_wire";
    let bytes = serde_json::to_vec(&record)?;
    // Admission frames can carry recovery material. Retain only the digest and replay log.
    let capture = dir.join("capture.sha256");
    let digest = replay_digest(&bytes);
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&capture)?
        .write_all(digest.as_bytes())?;
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--exact", &test, "--ignored", "--nocapture"])
        .env("C13_LIVE_CAPTURE_DIGEST", &digest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let write_result = child
        .stdin
        .take()
        .ok_or("C13 replay stdin absent")?
        .write_all(&bytes);
    let result = child.wait_with_output()?;
    let mut log = result.stdout;
    log.extend(result.stderr);
    std::fs::write(dir.join("replay.log"), &log)?;
    write_result?;
    let output = std::str::from_utf8(&log)?;
    if !result.status.success()
        || output
            .lines()
            .filter(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored"))
            .count()
            != 1
        || !output
            .lines()
            .any(|line| line == "C13_OBSERVER_REPLAY original-wire battle-panel=verified")
    {
        return Err(format!(
            "C13 named replay failed; see {}",
            dir.join("replay.log").display()
        )
        .into());
    }
    evidence(&format!(
        "C13_OBSERVER_REPLAY test={test} status=PASS capture={} replay={}",
        capture.display(),
        dir.join("replay.log").display()
    ));
    Ok(())
}

#[tokio::test]
#[ignore = "requires original frames piped by the live C13 row"]
async fn c13_client_replays_original_wire() -> TestResult {
    use std::io::Read;

    let mut bytes = Vec::new();
    const MAX_DOCUMENT_BYTES: u64 = 4 * 3 * 32 * 1024 * 1024 + 64 * 1024;
    std::io::stdin()
        .take(MAX_DOCUMENT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err("C13 live replay input missing or oversized".into());
    }
    let digest = std::env::var("C13_LIVE_CAPTURE_DIGEST")?;
    if digest != replay_digest(&bytes) {
        return Err("C13 replay capture digest mismatch".into());
    }
    let (owner, observer, fresh): (OwnerReplay, ObserverReplay, FreshReplay) =
        serde_json::from_slice(&bytes)?;
    let character = owner.character;
    replay_owner(owner)
        .await
        .map_err(|error| format!("C13 owner replay: {error}"))?;
    replay_observer(observer)
        .await
        .map_err(|error| format!("C13 observer replay: {error}"))?;
    harness_support::replay_production_path(
        &fresh.server,
        &fresh.commands,
        replay_admission(&character)?,
        async |session| {
            if session
                .actor_vitals()
                .is_none_or(|vitals| vitals.mana != fresh.expected_mana)
            {
                return Err("C13 replay fresh caster has the wrong mana".into());
            }
            for entity in session
                .world_entities()
                .ok_or("C13 replay fresh entity store absent")?
                .iter()
            {
                check_fresh_entity(entity, fresh.rat_identity)?;
            }
            check_fresh_appearances(&session.visible_appearances())?;
            harness_support::replay_asserted_logout(session, fresh.logout_marker).await?;
            check_fresh_events(session.take_events(), fresh.rat_identity)
        },
    )
    .await?;
    println!("\nC13_OBSERVER_REPLAY original-wire battle-panel=verified");
    Ok(())
}

fn replay_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    digest.push('\n');
    digest
}

fn summon_control() -> TestResult<oteryn_dev_client::ChatIntent> {
    use oteryn_dev_client::client_ui::chat::{ChatPanel, Mode, request};
    let mut panel = ChatPanel {
        selected: true,
        text: "utevo res \"rat\"".into(),
        ..ChatPanel::default()
    };
    request(&mut panel, Mode::Say, "")
        .ok_or_else(|| "C13 native chat control refused summon".into())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct OwnerReplay {
    server: Vec<u8>,
    commands: Vec<u8>,
    character: [u8; 16],
    path: Vec<ReplayStep>,
    stats_marker: (u64, u64),
    cast_marker: (u64, u64),
    mana_sequence: u64,
    cast_command: u64,
    logout_marker: (u64, u64),
}

async fn replay_owner(record: OwnerReplay) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character as character;
    let tab = character::CharacterTab::GeneralStats as u8;
    harness_support::replay_production_path(
        &record.server,
        &record.commands,
        replay_admission(&record.character)?,
        async |session| {
            session.service_through_marker(record.stats_marker).await?;
            let reply = session
                .gated_command(
                    character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                    character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                    &[tab, 0, 0, 50],
                )
                .await?;
            if reply.status != CommandStatus::Accepted || reply.payload.first() != Some(&tab) {
                return Err(format!("C13 replay GeneralStats refused: {reply:?}").into());
            }
            replay_route(session, record.path).await?;
            session.service_through_marker(record.cast_marker).await?;
            session.take_events(); // Setup precedes the checked cast interval.
            let before = session
                .actor_vitals()
                .ok_or("C13 replay vitals missing")?
                .mana;
            let outcome = session.chat(&summon_control()?).await?;
            if outcome.status != CommandStatus::Accepted
                || outcome.disposition != ChatDisposition::Ok
                || outcome.wait_seconds != 0
                || outcome.command_id != record.cast_command
                || outcome.result_server_sequence.checked_add(1) != Some(record.mana_sequence)
            {
                return Err(format!("C13 replay summon mismatch: {outcome:?}").into());
            }
            session
                .service_through_sequence(record.mana_sequence)
                .await?;
            if session.actor_vitals().map(|vitals| vitals.mana)
                != before.checked_sub(RAT_SUMMON_MANA)
            {
                return Err("C13 replay summon did not debit exactly 200 mana".into());
            }
            harness_support::replay_asserted_logout(session, record.logout_marker).await?;
            for event in session.take_events() {
                if !matches!(event, SessionEvent::InventoryCapacity(_)) {
                    reject_collateral(&event)?;
                }
            }
            Ok(())
        },
    )
    .await
}

fn replay_admission(
    character: &[u8; 16],
) -> TestResult<oteryn_dev_client::native_session::Admission<'static>> {
    Ok(oteryn_dev_client::native_session::Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: crate::foundation::CharacterId::decode(character)?,
        admission_material: b"c13-offline-replay",
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
        deadline: Duration::from_secs(20),
    })
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ReplayStep {
    direction: u8,
    marker: (u64, u64),
}

async fn replay_route(
    session: &mut harness_support::ReplaySession<'_, '_>,
    path: Vec<ReplayStep>,
) -> TestResult {
    for ReplayStep { direction, marker } in path {
        session.service_through_marker(marker).await?;
        let direction = oteryn_protocol_oteryn::world_spatial::decode_step_intent_profile(
            &[8, direction],
            true,
        )
        .map_err(|error| format!("C13 invalid replay route direction: {error:?}"))?;
        let outcome = session.step(direction).await?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
        {
            return Err(format!("C13 replay step refused: {outcome:?}").into());
        }
    }
    Ok(())
}

async fn replay_observer(record: ObserverReplay) -> TestResult {
    let ObserverReplay {
        server,
        commands,
        character,
        path,
        rat,
        caster,
        observer_cast_marker,
        entered,
        look_marker,
        before_owner_logout,
        ended,
        fresh_caster,
        logout_marker,
    } = record;
    let rat = EntityRef {
        identity: rat.0,
        generation: rat.1,
    };
    let caster = EntityRef {
        identity: caster.0,
        generation: caster.1,
    };
    use oteryn_client::play::{PlayEvent, play_channel, publish};
    use oteryn_dev_client::client_ui::battle::view::row_name;

    if observer_cast_marker.0 >= entered
        || entered > look_marker.0
        || look_marker.0 >= before_owner_logout.0
        || before_owner_logout.0 >= ended
    {
        return Err("C13 observer replay has invalid lifecycle markers".into());
    }
    harness_support::replay_production_path(
        &server,
        &commands,
        replay_admission(&character)?,
        async |session| {
            replay_route(session, path).await?;
            session.service_through_marker(observer_cast_marker).await?;
            session.take_events(); // The walk and baseline precede the asserted cast interval.
            let (link, _requests, outbox) = play_channel();
            let mut published = Vec::new();
            if publish(session, &outbox, &mut published)
                || link.filtered_battle_rows(0).iter().any(|row| row.entity == rat)
            {
                return Err("C13 Battle panel had the Rat before the cast".into());
            }
            while link.poll().is_some() {} // Consume the pre-cast publication.
            for (sequence, present) in [(entered, true), (ended, false)] {
                if !present {
                    session.service_through_marker(look_marker).await?;
                    observer_events(session.take_events(), Transition::Stable)?;
                    require_visible_pair(session.world_entities(), caster, rat)?;
                    require_live_rat(session, rat).await?;
                    session.service_through_marker(before_owner_logout).await?;
                    observer_events(session.take_events(), Transition::Stable)?;
                    require_visible_pair(session.world_entities(), caster, rat)?;
                }
                session.service_through_sequence(sequence).await?;
                let transition = if present {
                    Transition::Summon(rat)
                } else {
                    Transition::OwnerEnd { caster, rat }
                };
                if observer_events(session.take_events(), transition)?
                    .map(|delta| delta.server_sequence)
                    != Some(sequence)
                {
                    return Err("C13 replay missing exact lifecycle delta".into());
                }
                if publish(session, &outbox, &mut published) {
                    return Err("C13 Battle publication reset the active scope".into());
                }
                let mut published_appearances = None;
                while let Some(event) = link.poll() {
                    if let PlayEvent::Pushed(pushed) = event
                        && let Some(appearances) = pushed.appearances
                    {
                        if published_appearances.replace(appearances).is_some() {
                            return Err("C13 repeated shell appearance publication".into());
                        }
                    }
                }
                let appearances = published_appearances.ok_or("C13 shell appearance publication absent")?;
                let look = appearances.iter().find(|entry| entry.entity.entity == rat);
                let rows = link.filtered_battle_rows(0);
                let rat_rows = rows.iter().filter(|row| row.entity == rat).collect::<Vec<_>>();
                let caster_count = rows.iter().filter(|row| row.entity == caster).count();
                if present {
                    if !matches!(rat_rows.as_slice(), [row] if row.kind == EntityKind::Creature && row_name(row) == "Rat")
                        || caster_count != 1
                    {
                        return Err("C13 replay Battle panel omitted the Rat or caster".into());
                    }
                    if look.and_then(|entry| entry.look.as_ref()) != Some(&RAT_LOOK) {
                        return Err(format!("C13 replay Rat appearance mismatch: {look:?}").into());
                    }
                } else if !rat_rows.is_empty() || caster_count != 0 || look.is_some() {
                    return Err("C13 replay Battle panel retained the Rat or caster".into());
                }
            }

            harness_support::replay_asserted_logout(session, logout_marker).await?;
            observer_events(
                session.take_events(),
                Transition::FreshCaster(EntityRef {
                    identity: fresh_caster.0,
                    generation: fresh_caster.1,
                }),
            )?;
            Ok(())
        },
    )
    .await
}

#[cfg(test)]
mod observer_transition_tests {
    use super::*;
    use oteryn_dev_client::{AppliedDelta, EntityDetail, WorldSpatialEntity};

    const CASTER: EntityRef = EntityRef {
        identity: [1; 16],
        generation: 2,
    };
    const RAT: EntityRef = EntityRef {
        identity: [2; 16],
        generation: 1,
    };
    const OTHER: EntityRef = EntityRef {
        identity: [3; 16],
        generation: 1,
    };
    const END: Transition = Transition::OwnerEnd {
        caster: CASTER,
        rat: RAT,
    };
    const POSITION: ActorPosition = ActorPosition {
        x: 10,
        y: 10,
        floor: 7,
    };

    fn event(sequence: u64, enter: Vec<WorldSpatialEntity>, leave: Vec<EntityRef>) -> SessionEvent {
        SessionEvent::WorldSpatialEntities(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position: POSITION,
                enter,
                update: Vec::new(),
                leave,
            },
        })
    }

    #[test]
    fn rejects_removal_before_owner_logout() {
        assert!(
            observer_events(
                vec![event(1, vec![], vec![CASTER, RAT])],
                Transition::Stable
            )
            .is_err()
        );
        assert!(observer_events(vec![event(1, vec![], vec![RAT])], Transition::Stable).is_err());
    }

    #[test]
    fn rejects_separate_unrelated_departure_on_either_side_of_expected_pair() -> TestResult {
        let end = event(2, vec![], vec![CASTER, RAT]);
        assert!(observer_events(vec![end.clone()], END)?.is_some());
        assert!(observer_events(vec![event(1, vec![], vec![OTHER]), end.clone()], END).is_err());
        assert!(observer_events(vec![end, event(3, vec![], vec![OTHER])], END).is_err());
        assert!(
            observer_events(
                vec![event(4, vec![], vec![OTHER])],
                Transition::FreshCaster(CASTER)
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn rejects_world_replacement_even_before_a_followup_delta() {
        let event = SessionEvent::GatedSnapshotReplaced(AppliedDelta {
            server_sequence: 1,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_dev_client::native_session::GatedSnapshot {
                domain_id: 1,
                snapshot_type: 1,
                revision: 2,
                payload: Vec::new(),
            },
        });
        assert!(observer_events(vec![event], Transition::Stable).is_err());
    }

    #[test]
    fn fresh_check_rejects_unnamed_and_renamed_original_creature() {
        let mut creature = WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Creature,
            entity: RAT,
            position: POSITION,
            detail: EntityDetail::Actor {
                direction: oteryn_protocol_oteryn::world_spatial::StepDirection::North,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        assert!(check_fresh_entity(&creature, RAT.identity).is_err());
        creature.entity = OTHER;
        assert!(check_fresh_entity(&creature, RAT.identity).is_err());
        creature.display_name =
            Some(oteryn_dev_client::native_session::EntityDisplayName::new("Other").unwrap());
        assert!(check_fresh_entity(&creature, RAT.identity).is_ok());
        assert!(
            check_fresh_appearances(&[oteryn_dev_client::native_session::VisibleAppearance {
                entity: creature,
                forge_stacks: None,
                light: None,
                look: Some(RAT_LOOK),
            }])
            .is_err()
        );
        creature.entity = RAT;
        assert!(check_fresh_entity(&creature, RAT.identity).is_err());
    }

    #[test]
    fn rejects_a_separately_published_corpse_after_the_expected_removal() {
        let corpse = WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Corpse,
            entity: EntityRef {
                generation: 0,
                ..OTHER
            },
            position: POSITION,
            detail: EntityDetail::Object {
                item_definition_ref: 1,
                quantity: 1,
                item_handle: None,
            },
        };
        assert!(reject_collateral(&event(2, vec![corpse], vec![])).is_err());
        assert!(
            observer_events(
                vec![
                    event(1, vec![], vec![CASTER, RAT]),
                    event(2, vec![corpse], vec![])
                ],
                END,
            )
            .is_err()
        );
        assert!(
            observer_events(
                vec![event(2, vec![corpse], vec![])],
                Transition::FreshCaster(CASTER)
            )
            .is_err()
        );
    }
}
