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

const FIELD_CAPABILITIES: &[u32] = &[6, 286];
// Global Rat species data: https://tibia.fandom.com/wiki/Rat (summon = 200).
const RAT_SUMMON_MANA: u32 = 200;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(capture(clients)))
            .await;
    match result.unwrap_or_else(|_| Err("C13.client journey timeout".into())) {
        Ok(()) => evidence(
            "e2e_all scenario=C13.client status=FAIL evidence=original-frame-replay-required-live-assertions-passed",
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

fn reject_collateral(event: &SessionEvent) -> TestResult {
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

/// Consume the entire delivered batch, including frames after the expected delta.
async fn next_delta(
    observer: &mut oteryn_dev_client::DevClientSession,
    what: &str,
    rat: EntityRef,
    entering: bool,
) -> TestResult<WorldSpatialEntitiesDelta> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let mut matched = None;
        for event in observer.take_events() {
            reject_collateral(&event)?;
            let SessionEvent::WorldSpatialEntities(delta) = event else {
                continue;
            };
            let enters = delta.value.enter.iter().any(|entity| entity.entity == rat);
            let leaves = delta.value.leave.contains(&rat);
            if !enters && !leaves {
                continue;
            }
            if enters != entering || leaves == entering || matched.is_some() {
                return Err(format!(
                    "C13.client unexpected Rat transition at {}",
                    delta.server_sequence
                )
                .into());
            }
            matched = Some(delta.value);
        }
        if let Some(delta) = matched {
            return Ok(delta);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("C13.client observer never applied {what}").into());
        }
        observer.service_liveness(Duration::from_millis(25)).await?;
    }
}

async fn walk_once(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    let mut ready = tokio::time::Instant::now();
    for &direction in path {
        tokio::time::sleep_until(ready).await;
        let before = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, before, direction).ok_or("C13.client invalid planned step")?;
        let reply = client.step(direction).await?;
        let actual = tile(client.world_spatial().actor_position)?;
        if reply.disposition == StepDisposition::Blocked {
            let occupants = client.world_entities().into_iter().flat_map(|entities| {
                entities.iter().filter_map(|entry| {
                    (tile(entry.position).ok() == Some(expected)).then_some(entry.entity)
                })
            });
            let occupant = harness_support::route_occupant(actual == before, occupants)?;
            return Err(format!("C13.client blocked planned step {direction:?} to {expected:?} by {occupant:?}: {reply:?}").into());
        }
        if reply.status != CommandStatus::Accepted
            || reply.disposition != StepDisposition::Moved
            || reply.world_spatial_delta.is_none()
            || actual != expected
        {
            return Err(format!("C13.client first step {direction:?} from {before:?}: {reply:?}, expected {expected:?}, got {actual:?}").into());
        }
        ready = tokio::time::Instant::now() + Duration::from_millis(u64::from(reply.step_wait_ms));
    }
    Ok(())
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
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
    let mut owner = connect_character(&owner_clients, 0x2d, 0).await?;
    let owner_session = owner.join_snapshot().game_session_id;
    if owner_session == seed_session {
        return Err("C13.client seed logout did not end the session".into());
    }
    let level = full_e2ef7::player_level(&mut owner).await?;
    if level != CASTER_LEVEL {
        return Err(
            format!("C13.client caster preparation level={level} expected={CASTER_LEVEL}").into(),
        );
    }
    let mut observer = connect_character(clients, 0x2e, 0).await?;
    if !FIELD_CAPABILITIES
        .iter()
        .all(|capability| observer.selected_capabilities().contains(capability))
    {
        return Err("C13.client observer lacks entity capabilities 6 and 286".into());
    }
    let from = tile(owner.world_spatial().actor_position)?;
    let path = route(world, from, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|entry| !entry.protection_zone())
    })
    .ok_or("C13.client has no route outside protection zone")?;
    walk_once(&mut owner, world, &path).await?;
    let spot = tile(owner.world_spatial().actor_position)?;
    let near = |at: TilePos| {
        at != spot
            && at.floor == spot.floor
            && at.x.abs_diff(spot.x).max(at.y.abs_diff(spot.y)) <= 2
    };
    let approach = route(world, tile(observer.world_spatial().actor_position)?, near)
        .ok_or("C13.client observer has no route next to the owner")?;
    walk_once(&mut observer, world, &approach).await?;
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
    if baseline_entities.iter().any(is_rat) {
        return Err("C13.client observer already sees a Rat before casting".into());
    }
    let inventory_before = owner
        .inventory()
        .cloned()
        .ok_or("caster inventory absent")?;
    let mana_before = owner
        .actor_vitals()
        .ok_or("C13.client caster vitals absent")?
        .mana;
    let expected_mana = mana_before
        .checked_sub(RAT_SUMMON_MANA)
        .ok_or("C13.client caster lacks 200 mana")?;
    let reply = owner
        .chat(&oteryn_dev_client::client_runtime::chat::ChatIntent::Say {
            mode: oteryn_dev_client::client_runtime::chat::ChatSpeechMode::Say,
            text: "utevo res \"rat\"".into(),
        })
        .await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != ChatDisposition::Ok {
        return Err(format!("C13.client summon refused: {reply:?}").into());
    }
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let receipt: (Vec<u8>, String, i64, i64) = sqlx::query_as(
        "SELECT uuid_send(d.actor_placement_identity), d.actor_local_generation::text,
                (convert_from(r.cost, 'UTF8')::jsonb->>'mana_before')::bigint,
                (convert_from(r.cost, 'UTF8')::jsonb->>'mana_after')::bigint
         FROM game_spell_direct_companion_acquisition_receipts d
         JOIN game_spell_item_receipts r USING (transaction_id)
         WHERE d.master_game_session_id = $1::uuid
           AND r.game_session_id = d.master_game_session_id
           AND r.command_id = $2::text::numeric
           AND d.master_placement_identity = encode($3, 'hex')::uuid
           AND d.creature_key = 'oteryn:creature.rat'
           AND d.source_kind = 1
           AND r.character_id = $4::uuid",
    )
    .bind(uuid_text(owner_session.as_bytes()))
    .bind(reply.command_id.to_string())
    .bind(owner_entity.identity.as_slice())
    .bind(uuid_text(&owner_clients.characters[0]))
    .fetch_one(&mut db)
    .await?;
    let rat = EntityRef {
        identity: receipt.0.as_slice().try_into()?,
        generation: receipt.1.parse()?,
    };
    let spawn = next_delta(&mut observer, "the summon enter delta", rat, true).await?;
    let [entered] = spawn.enter.as_slice() else {
        return Err("C13.client summon enter includes unrelated entities".into());
    };
    if rat.generation == 0 || !is_rat(entered) || !spawn.leave.is_empty() {
        return Err("C13.client spawn delta is not an isolated summon enter".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let events = owner.take_events();
        for event in &events {
            reject_collateral(event)?;
        }
        let mut vitals = events.iter().filter_map(|event| match event {
            SessionEvent::ActorVitals(delta) => Some(delta),
            _ => None,
        });
        if let Some(delta) = vitals.next() {
            if vitals.next().is_some() || delta.value.mana != expected_mana {
                return Err("C13.client unexpected vitals publication after cast".into());
            }
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C13.client missing cast mana publication".into());
        }
        owner.service_liveness(Duration::from_millis(25)).await?;
    }
    if owner
        .actor_vitals()
        .is_none_or(|vitals| vitals.mana != expected_mana)
    {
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
    }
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
    let ended = next_delta(&mut observer, "the owner-end leave delta", rat, false).await?;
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
    let fresh = connect_character(&owner_clients, 0x2d, 0).await?;
    if fresh.inventory() != Some(&inventory_before)
        || fresh.join_snapshot().game_session_id == owner_session
        || fresh
            .actor_vitals()
            .is_none_or(|vitals| vitals.mana != expected_mana)
        || fresh
            .world_entities()
            .is_none_or(|entities| entities.iter().any(is_rat))
    {
        return Err("C13.client relog restored the summon or lost the mana debit".into());
    }

    if (receipt.2, receipt.3) != (i64::from(mana_before), i64::from(expected_mana)) {
        return Err("C13.client durable cast receipt disagrees with the exact mana debit".into());
    }

    let mut fresh = fresh;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    harness_support::asserted_logout(&mut observer, clients.url).await?;
    for event in observer.take_events() {
        reject_collateral(&event)?;
        if let SessionEvent::WorldSpatialEntities(delta) = event
            && (delta.value.enter.iter().any(is_rat) || delta.value.leave.contains(&rat))
        {
            return Err(format!(
                "C13.client late Rat transition at {}",
                delta.server_sequence
            )
            .into());
        }
    }
    Ok(())
}
