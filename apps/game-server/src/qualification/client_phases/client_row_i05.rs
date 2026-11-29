//! I05 native-client replay capture.
//!
//! The real consumer is `crates/session/src/domain_dispatch.rs`,
//! `Session::apply_delta`'s `STATE_DOMAIN_CHARACTER_INVENTORY` arm. It decodes
//! the domain-9 payload, replaces `Session::inventory`, and exposes that state
//! through `crates/session/src/session_access.rs::Session::inventory` (and thus
//! `tools/dev-client/src/lib.rs::DevClientSession::inventory`).
use super::*;
use oteryn_dev_client::client_runtime::inventory::MoveRequest;
use oteryn_dev_client::native_session as native;
use oteryn_protocol_oteryn::item_view as items;
use std::num::NonZeroU32;

const ENERGY_RING: u32 = 3051;
const ACTIVE_ENERGY_RING: u32 = 3088;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::observe(capture(clients)).await;
    evidence(&format!(
        "e2e_all scenario=I05.client status={}{}",
        if result.is_ok() { "CAPTURED" } else { "FAIL" },
        result
            .as_ref()
            .err()
            .map_or(String::new(), |error| format!(" evidence={error}"))
    ));
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_Q_I05_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let index = provisioning::item_index()?;
    let base = provisioning::item_reference(&index, ENERGY_RING)?;
    let active = provisioning::item_reference(&index, ACTIVE_ENERGY_RING)?;

    let mut client = prepare_loot_character(clients, 0xc0).await?;
    acquire_ring(&mut client, clients, base, active).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let durable_before = durable_inventory(&mut database, clients.characters[0]).await?;
    let instance = durable_ring(&durable_before, ENERGY_RING, false)?
        .id
        .clone();
    let (live, frames, commands) = native::test_support::capture_exchange(async {
        let mut client = connect_equip_capture(clients, 0xb3).await?;
        let first_capacity_sequence = client.last_server_sequence() + 1;
        let handle = ring_custody(
            client.inventory().ok_or("i05-grant-inventory-missing")?,
            base,
            active,
            false,
        )?;
        let delta = move_ring(
            client.session_mut(),
            handle,
            items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
        )
        .await?;
        verify_move_custody(&delta.value, base, active, true, handle)?;
        Ok::<_, Box<dyn std::error::Error>>((client, first_capacity_sequence))
    })
    .await;
    let (client, initial_sequence) = live?;
    let (capacity, carried) =
        committed_capacity(&mut database, clients.characters[0], &durable_before).await?;
    harness_support::capacity_baseline(
        &frames,
        client.selected_capabilities(),
        capacity,
        carried,
        initial_sequence,
    )?;

    replay_equip(
        "client",
        clients.characters[0],
        client.join_snapshot().game_session_id,
        frames,
        commands,
        base,
        active,
    )
    .await?;
    let equipped = durable_inventory(&mut database, clients.characters[0]).await?;
    check_durable_move(&durable_before, &equipped, &instance, ENERGY_RING, true)?;
    logout(client, clients.url).await?;
    let equipped_at_release = durable_inventory(&mut database, clients.characters[0]).await?;
    check_durable_move(
        &equipped,
        &equipped_at_release,
        &instance,
        ENERGY_RING,
        true,
    )?;

    let mut client =
        relog_with_capacity(clients, 0xb4, &mut database, &equipped_at_release).await?;
    if durable_inventory(&mut database, clients.characters[0]).await? != equipped_at_release {
        return Err("i05-equipped-inventory-changed-after-admission".into());
    }
    unequip(client.session_mut(), base, active).await?;
    let carried = durable_inventory(&mut database, clients.characters[0]).await?;
    check_durable_move(
        &equipped_at_release,
        &carried,
        &instance,
        ENERGY_RING,
        false,
    )?;
    logout(client, clients.url).await?;

    let client = relog_with_capacity(clients, 0xb5, &mut database, &carried).await?;
    ring_custody(
        client.inventory().ok_or("i05-final-inventory-missing")?,
        base,
        active,
        false,
    )?;
    if durable_inventory(&mut database, clients.characters[0]).await? != carried {
        return Err("i05-unequipped-inventory-changed-after-admission".into());
    }
    logout(client, clients.url).await?;
    evidence("I05_CLIENT_CHECK PASS observed=base-to-active+active-to-base+inactive-after-relog");
    Ok(())
}

/// Global backpack (2854, 18 oz) and Energy Ring (3051/3088, 0.8 oz),
/// plus the accepted Global 600 oz base and the Formulae 1205374 Knight curve.
pub(super) async fn committed_capacity(
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
    inventory: &[DurableItem],
) -> TestResult<(
    oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
    u64,
)> {
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;

    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING(character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(database)
    .await?;
    if vocation != "knight" || level < 1 {
        return Err(
            format!("i05-unexpected-capacity-profile:level={level}:vocation={vocation}").into(),
        );
    }
    let capacity = u64::try_from(if level < 8 {
        59_000 + 1_000 * level
    } else {
        47_000 + 2_500 * level
    })?;
    // Item weights in hundredths of an ounce, from the individual TibiaWiki item pages.
    let carried = inventory.iter().try_fold(0_u64, |carried, item| {
        let weight = match item.definition.as_str() {
            "oteryn:item.tibia.i2854" | "oteryn:item.tibia.i3003" => 1_800,
            "oteryn:item.tibia.i3276" | "oteryn:item.tibia.i3457" => 3_500,
            "oteryn:item.tibia.i266" | "oteryn:item.tibia.i268" => 270,
            // Global reduced Gold Coin weight to 0.01 oz on 2025-10-21.
            "oteryn:item.tibia.i3031" => 1,
            "oteryn:item.tibia.i3272" => 1_500,
            "oteryn:item.tibia.i3355" => 2_200,
            "oteryn:item.tibia.i34017" => 500,
            "oteryn:item.tibia.i3412" => 4_000,
            "oteryn:item.tibia.i3552" => 900,
            "oteryn:item.tibia.i3559" => 1_800,
            "oteryn:item.tibia.i3561" => 2_400,
            "oteryn:item.tibia.i3578" => 520,
            "oteryn:item.tibia.i3051" | "oteryn:item.tibia.i3088" => 80,
            _ => return Err(format!("i05-no-global-weight-for:{}", item.definition).into()),
        };
        Ok::<_, Box<dyn std::error::Error>>(carried + weight * u64::try_from(item.quantity)?)
    })?;
    let committed =
        InventoryCapacity::from_carried(capacity, carried).ok_or("i05-capacity-out-of-range")?;
    Ok((committed, carried))
}

/// Check the first post-admission frame against the pre-relog durable custody.
pub(super) async fn relog_with_capacity(
    clients: &SeamClients<'_>,
    tag: u8,
    database: &mut sqlx::PgConnection,
    inventory: &[DurableItem],
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let (capacity, carried) =
        committed_capacity(database, clients.characters[0], inventory).await?;
    let (result, frames, _) = native::test_support::capture_exchange(async {
        let mut client = connect_character(clients, tag, 0).await?;
        let initial_sequence = client.last_server_sequence() + 1;
        client
            .session_mut()
            .service_one_frame(Duration::from_secs(5))
            .await?;
        Ok::<_, Box<dyn std::error::Error>>((client, initial_sequence))
    })
    .await;
    let (client, initial_sequence) = result?;
    harness_support::capacity_baseline(
        &frames,
        client.selected_capabilities(),
        capacity,
        carried,
        initial_sequence,
    )?;
    Ok(client)
}

/// Negotiate a live inventory session without unrelated startup queries
/// that the shipping client would otherwise issue before the drag.
pub(super) async fn connect_equip_capture(
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    use oteryn_protocol_oteryn::{
        daily_reward::{CAPABILITY_DAILY_REWARD_V1, CAPABILITY_DAILY_REWARD_V2},
        personal_map_marks::CAPABILITY_PERSONAL_MAP_MARKS_V1,
        server_info::CAPABILITY_SERVER_INFO_V1,
    };
    let capabilities = oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES
        .iter()
        .copied()
        .filter(|capability| {
            !matches!(
                *capability,
                CAPABILITY_DAILY_REWARD_V1
                    | CAPABILITY_DAILY_REWARD_V2
                    | CAPABILITY_PERSONAL_MAP_MARKS_V1
                    | CAPABILITY_SERVER_INFO_V1
            )
        })
        .collect::<Vec<_>>();
    connect_character_with_capabilities(clients, tag, 0, &capabilities).await
}

pub(super) async fn prepare_loot_character(
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let mut client = connect_character(clients, tag, 0).await?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    evidence(&format!(
        "FIXTURE row=I05 session={session} vocation=knight level=625 weapon=starter_rapier"
    ));
    request_fixture_control(session, "--profile", "i05-loot-knight".to_owned()).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    let client = connect_character(clients, tag + 1, 0).await?;
    let rapier = provisioning::item_reference(&provisioning::item_index()?, 3272)?;
    let inventory = client.inventory().ok_or("i05-fixture-inventory-missing")?;
    let mut weapons = inventory
        .equipment
        .iter()
        .filter(|slot| slot.slot == items::EquipmentSlot::RightHand);
    if !weapons
        .next()
        .is_some_and(|slot| slot.item.item_definition_ref == rapier && slot.item.count.get() == 1)
        || weapons.next().is_some()
    {
        return Err(format!("i05-starter-rapier-custody-mismatch:{inventory:?}").into());
    }
    Ok(client)
}

pub(super) async fn acquire_ring(
    client: &mut oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    base: NonZeroU32,
    active: NonZeroU32,
) -> TestResult {
    let inventory = client
        .inventory()
        .ok_or("i05-acquisition-inventory-missing")?;
    if inventory
        .main_backpack
        .iter()
        .chain(inventory.entries.iter())
        .chain(inventory.equipment.iter().map(|item| &item.item))
        .any(|item| item.item_definition_ref == base || item.item_definition_ref == active)
    {
        return Err("i05-ring-preexists-acquisition".into());
    }
    const CREATURE: &str = "oteryn:creature.energy_elemental";
    // Global Energy Elemental drops Energy Rings:
    // https://tibia.fandom.com/wiki/Energy_Ring
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let start = tile(client.world_spatial().actor_position)?;
    let snapshot = world.clone();
    let path = route_work(client, move || {
        route(&snapshot, start, |at| {
            snapshot
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
                && [
                    StepDirection::North,
                    StepDirection::East,
                    StepDirection::South,
                    StepDirection::West,
                ]
                .into_iter()
                .filter(|direction| destination(&snapshot, at, *direction).is_some())
                .count()
                    >= 3
        })
        .ok_or("i05-loot-route-no-open-ground".into())
    })
    .await?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    super::full_row_i05::walk_once(client, world, &path, &mut database).await?;

    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let previous = client
        .inventory()
        .ok_or("i05-loot-baseline-missing")?
        .clone();
    let spawn = request_spawn(session.clone(), format!("{CREATURE}/i05-ring")).await?;
    let target = parse_spawned_entity(&spawn)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=I05 session={session} creature={CREATURE} entity={target:?}"
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while client
        .world_entities()
        .and_then(|entities| entities.get(&target))
        .is_none()
    {
        loot_frame(client, deadline).await?;
        check_item_events(client.take_events(), None)?;
    }
    if client
        .world_entities()
        .and_then(|entities| entities.get(&target))
        .is_none_or(|entity| entity.kind != oteryn_dev_client::EntityKind::Creature)
    {
        return Err(format!("i05-loot-spawn-kind-mismatch:{target:?}").into());
    }
    use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightModes};
    let modes = client
        .session_mut()
        .set_fight_modes(&FightModes {
            chase: ChaseMode::Chase,
            ..FightModes::DEFAULT
        })
        .await?;
    if modes.disposition != AttackIntentDisposition::Ok || modes.status != CommandStatus::Accepted {
        return Err(format!("i05-loot-mode-refused:{modes:?}").into());
    }
    let attack = client.session_mut().attack_target(Some(&target)).await?;
    if attack.disposition != AttackIntentDisposition::Ok || attack.status != CommandStatus::Accepted
    {
        return Err(format!("i05-loot-attack-refused:{attack:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while let Some(entity) = client
        .world_entities()
        .and_then(|entities| entities.get(&target))
    {
        let last_seen = *entity;
        loot_frame(client, deadline)
            .await
            .map_err(|error| format!("i05-loot-kill:target={last_seen:?}:error={error}"))?;
        check_item_events(client.take_events(), None)?;
    }
    let receipt = committed_hunt_death_observed(
        client,
        clients,
        Some(clients.characters[0]),
        CREATURE,
        target,
        tokio::time::Instant::now() + Duration::from_secs(10),
        |events| check_item_events(events, None),
    )
    .await?;
    let corpse_id = receipt.actor.corpse_identity();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let corpse = loop {
        if let Some(corpse) = client.world_entities().and_then(|entities| {
            entities.iter().find(|entity| {
                entity.entity.identity == corpse_id
                    && entity.kind == oteryn_dev_client::EntityKind::Corpse
            })
        }) {
            break match corpse.detail {
                oteryn_dev_client::EntityDetail::Object {
                    item_handle: Some(handle),
                    ..
                }
                | oteryn_dev_client::EntityDetail::ObjectWithAppearance {
                    item_handle: Some(handle),
                    ..
                } => handle,
                _ => return Err("i05-no-server-corpse-handle".into()),
            };
        }
        loot_frame(client, deadline).await?;
        check_item_events(client.take_events(), None)?;
    };
    let opened = client.use_item(corpse).await?;
    if opened.status != CommandStatus::Accepted
        || opened.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("i05-loot-open-refused:{opened:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let open_sequence = opened.result_server_sequence + 1;
    let loot = loop {
        let mut opened = None;
        for event in client.take_events() {
            match event {
                oteryn_dev_client::SessionEvent::OpenContainer(delta)
                    if delta.value.container_handle == Some(corpse)
                        && delta.server_sequence == open_sequence
                        && opened.is_none() =>
                {
                    opened = Some(delta.value);
                }
                other => check_item_events(vec![other], None)?,
            }
        }
        if let Some(loot) = opened {
            break loot;
        }
        loot_frame(client, deadline).await?;
    };
    let rings = loot
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == base)
        .collect::<Vec<_>>();
    let [ring] = rings.as_slice() else {
        return Err(format!(
            "i05-energy-elemental-ring-drop-count:{}:target={target:?}:corpse={corpse}",
            rings.len()
        )
        .into());
    };
    if ring.count.get() != 1 {
        return Err(format!("i05-corpse-ring-quantity:{}", ring.count).into());
    }
    let moved = client
        .move_item(&items::ItemMoveIntent {
            source: ring.handle,
            destination: items::ItemMoveDestination::MainBackpack,
        })
        .await?;
    let result_sequence = moved.result_server_sequence;
    let command_id = moved.command_id;
    if moved.status != CommandStatus::Accepted || moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!(
            "i05-loot-move-refused:command_id={command_id}:sequence={result_sequence}:{moved:?}"
        )
        .into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut inventory_seen = false;
    let mut corpse_seen = false;
    let mut expected_corpse = loot.clone();
    expected_corpse
        .entries
        .retain(|item| item.handle != ring.handle);
    while !inventory_seen || !corpse_seen {
        for event in client.take_events() {
            match event {
                oteryn_dev_client::SessionEvent::Inventory(delta) if !inventory_seen => {
                    let handle = ring_custody(&delta.value, base, active, false)?;
                    if delta.server_sequence != result_sequence + 2
                        || !corpse_seen
                        || handle != ring.handle
                        || without_handle(&delta.value, handle) != previous
                        || client.inventory() != Some(&delta.value)
                    {
                        return Err(format!("i05-loot-inventory-frame-mismatch:{delta:?}").into());
                    }
                    inventory_seen = true;
                    evidence(&format!(
                        "I05_ACQUIRED creature={target:?} corpse={corpse} command_id={command_id} server_sequence={} carried_handle={handle}",
                        delta.server_sequence
                    ));
                }
                oteryn_dev_client::SessionEvent::OpenContainer(delta)
                    if !corpse_seen
                        && delta.value == expected_corpse
                        && delta.server_sequence == result_sequence + 1 =>
                {
                    corpse_seen = true;
                }
                other => check_item_events(vec![other], None)?,
            }
        }
        if !inventory_seen || !corpse_seen {
            loot_frame(client, deadline).await?;
        }
    }
    ring_custody(
        client.inventory().ok_or("i05-loot-inventory-missing")?,
        base,
        active,
        false,
    )?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    loop {
        if client
            .session_mut()
            .combat_state()
            .is_some_and(|state| !state.in_fight)
        {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("i05-acquisition-combat-lock-remained-active".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        check_item_events(client.take_events(), None)?;
    }
}

async fn loot_frame(
    client: &mut oteryn_dev_client::DevClientSession,
    deadline: tokio::time::Instant,
) -> TestResult {
    if tokio::time::Instant::now() >= deadline {
        return Err("i05-loot-wire-deadline".into());
    }
    client
        .session_mut()
        .service_one_frame(Duration::from_millis(50))
        .await?;
    verdict::Harness::global().progress("i05-acquisition");
    Ok(())
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
pub(super) struct DurableItem {
    pub(super) id: String,
    pub(super) definition: String,
    definition_revision: String,
    item_revision: String,
    lifecycle: i16,
    location: String,
    quantity: i64,
    ordinal: String,
    pub(super) remaining_ms: Option<i64>,
    pub(super) timer_revision: Option<String>,
}

pub(super) async fn durable_inventory(
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
) -> TestResult<Vec<DurableItem>> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE held(id, location, ordinal, depth) AS (
           SELECT item_instance_id, 'backpack'::text, ''::text, 0
           FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, 'entry', placement_ordinal::text, 0
           FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, 'slot:' || slot, '', 0
           FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT n.item_instance_id, n.parent_item_instance_id::text, n.placement_ordinal::text, h.depth + 1
           FROM held h JOIN game_item_nested_entries n ON n.parent_item_instance_id=h.id
           WHERE h.depth < 8
         )
         SELECT i.item_instance_id::text AS id, i.definition_production_key AS definition,
                i.definition_revision_ref AS definition_revision, i.state_revision::text AS item_revision,
                i.lifecycle, h.location, h.ordinal, i.quantity, t.remaining_ms,
                t.state_revision::text AS timer_revision
         FROM held h JOIN game_item_instances i ON i.item_instance_id=h.id
         LEFT JOIN game_item_timed_states t USING(item_instance_id)
         ORDER BY h.location, h.ordinal, i.item_instance_id",
    )
    .bind(character.as_slice())
    .fetch_all(database)
    .await?)
}

pub(super) fn durable_ring(
    inventory: &[DurableItem],
    id: u32,
    equipped: bool,
) -> TestResult<&DurableItem> {
    let key = format!("oteryn:item.tibia.i{id}");
    let location = if equipped { "slot:8" } else { "entry" };
    let rings = inventory
        .iter()
        .filter(|item| {
            item.definition == "oteryn:item.tibia.i3051"
                || item.definition == "oteryn:item.tibia.i3088"
                || item.location == "slot:8"
        })
        .collect::<Vec<_>>();
    match rings.as_slice() {
        [ring]
            if ring.definition == key
                && ring.location == location
                && ring.quantity == 1
                && ring.lifecycle == 1 =>
        {
            Ok(ring)
        }
        _ => Err(format!("i05-durable-custody:{rings:?}").into()),
    }
}

pub(super) fn check_durable_move(
    before: &[DurableItem],
    after: &[DurableItem],
    instance: &str,
    definition: u32,
    equipped: bool,
) -> TestResult {
    if durable_ring(after, definition, equipped)?.id != instance
        || !before
            .iter()
            .filter(|item| item.id != instance)
            .eq(after.iter().filter(|item| item.id != instance))
    {
        return Err(format!("i05-durable-substitution-or-collateral:instance={instance}:before={before:?}:after={after:?}").into());
    }
    Ok(())
}

pub(super) fn ring_custody(
    inventory: &items::CharacterInventory,
    base: NonZeroU32,
    active: NonZeroU32,
    equipped: bool,
) -> TestResult<items::ItemHandle> {
    if inventory
        .main_backpack
        .as_ref()
        .is_some_and(|item| item.item_definition_ref == base || item.item_definition_ref == active)
    {
        return Err("i05-ring-in-main-backpack-equipment-slot".into());
    }
    let ring_entries = inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == base || entry.item_definition_ref == active)
        .collect::<Vec<_>>();
    let slots = inventory
        .equipment
        .iter()
        .filter(|entry| {
            entry.slot == items::EquipmentSlot::Ring
                || entry.item.item_definition_ref == base
                || entry.item.item_definition_ref == active
        })
        .collect::<Vec<_>>();
    let handle: TestResult<items::ItemHandle> = match (
        equipped,
        ring_entries.as_slice(),
        slots.as_slice(),
    ) {
        (true, [], [slot])
            if slot.slot == items::EquipmentSlot::Ring
                && slot.item.item_definition_ref == active
                && slot.item.count.get() == 1
                && !inventory
                    .entries
                    .iter()
                    .any(|entry| entry.handle == slot.item.handle) =>
        {
            Ok(slot.item.handle)
        }
        (false, [entry], [])
            if entry.item_definition_ref == base
                && entry.count.get() == 1
                && inventory
                    .entries
                    .iter()
                    .filter(|item| item.handle == entry.handle)
                    .count()
                    == 1 =>
        {
            Ok(entry.handle)
        }
        _ => Err(format!(
            "i05-ring-custody-mismatch:equipped={equipped}:carried={ring_entries:?}:slots={slots:?}"
        )
        .into()),
    };
    let handle = handle?;
    let occurrences = inventory
        .main_backpack
        .iter()
        .chain(inventory.entries.iter())
        .chain(inventory.equipment.iter().map(|slot| &slot.item))
        .filter(|entry| entry.handle == handle)
        .count();
    if occurrences != 1 {
        return Err(format!("i05-nonunique-ring-handle:{handle}:count={occurrences}").into());
    }
    Ok(handle)
}

pub(super) fn verify_move_custody(
    inventory: &items::CharacterInventory,
    base: std::num::NonZeroU32,
    active: std::num::NonZeroU32,
    equipped: bool,
    source: items::ItemHandle,
) -> TestResult<items::ItemHandle> {
    let observed = ring_custody(inventory, base, active, equipped)?;
    if observed != source {
        return Err(
            format!("i05-move-substituted-ring:source={source}:observed={observed}").into(),
        );
    }
    Ok(observed)
}

fn inventory_applied(
    retained: Option<&items::CharacterInventory>,
    event: &items::CharacterInventory,
) -> bool {
    retained == Some(event)
}

pub(super) async fn move_ring<S: native::SessionStream>(
    client: &mut native::Session<S>,
    source: items::ItemHandle,
    destination: items::ItemMoveDestination,
) -> TestResult<oteryn_dev_client::AppliedDelta<items::CharacterInventory>> {
    let before = client
        .inventory()
        .ok_or("i05-move-before-inventory-missing")?
        .clone();
    let containers = client.container_views().cloned();
    let open = client.open_container().cloned();
    check_item_events(client.take_events(), None)?;
    let command_id = client.next_command_id();
    let moved = client
        .move_item_counted(MoveRequest {
            source,
            destination,
            count: None,
        })
        .await?;
    let result_sequence = client.last_server_sequence();
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("i05-ring-move-refused:command_id={command_id}:server_sequence={result_sequence}:{moved:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let events = client.take_events();
        let delta = events
            .iter()
            .find_map(|event| match event {
                oteryn_dev_client::SessionEvent::Inventory(delta) => Some(delta),
                _ => None,
            })
            .cloned();
        check_item_events(events, delta.as_ref().map(|delta| delta.server_sequence))?;
        if let Some(delta) = delta {
            if delta.server_sequence != result_sequence + 1 {
                return Err("i05-inventory-delta-not-immediately-after-move-result".into());
            }
            if !inventory_applied(client.inventory(), &delta.value) {
                return Err("i05-inventory-event-not-applied-to-session".into());
            }
            if without_handle(&delta.value, source) != without_handle(&before, source)
                || client.container_views() != containers.as_ref()
                || client.open_container() != open.as_ref()
            {
                return Err("i05-ring-move-changed-unrelated-items".into());
            }
            return Ok(delta);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("i05-ring-move-inventory-delta-missing".into());
        }
        client.service_one_frame(Duration::from_millis(20)).await?;
    }
}

pub(super) fn without_handle(
    inventory: &items::CharacterInventory,
    source: items::ItemHandle,
) -> items::CharacterInventory {
    let mut rest = inventory.clone();
    rest.entries.retain(|entry| entry.handle != source);
    rest.equipment.retain(|entry| entry.item.handle != source);
    rest
}

pub(super) fn check_item_events(
    events: Vec<oteryn_dev_client::SessionEvent>,
    mut expected_sequence: Option<u64>,
) -> TestResult {
    for event in events {
        match event {
            oteryn_dev_client::SessionEvent::Inventory(delta)
                if expected_sequence.take() == Some(delta.server_sequence) => {}
            oteryn_dev_client::SessionEvent::Inventory(_)
            | oteryn_dev_client::SessionEvent::ContainerViews(_)
            | oteryn_dev_client::SessionEvent::OpenContainer(_) => {
                return Err(format!("i05-unexpected-item-event:{event:?}").into());
            }
            _ => {}
        }
    }
    Ok(())
}

async fn logout(mut client: oteryn_dev_client::DevClientSession, url: &str) -> TestResult {
    check_item_events(client.take_events(), None)?;
    harness_support::asserted_logout(&mut client, url).await?;
    check_item_events(client.take_events(), None)
}

async fn unequip<S: native::SessionStream>(
    session: &mut native::Session<S>,
    base: std::num::NonZeroU32,
    active: std::num::NonZeroU32,
) -> TestResult<items::ItemHandle> {
    let handle = ring_custody(
        session
            .inventory()
            .ok_or("i05-initial-equipped-inventory-missing")?,
        base,
        active,
        true,
    )?;
    let removed = move_ring(session, handle, items::ItemMoveDestination::MainBackpack).await?;
    verify_move_custody(&removed.value, base, active, false, handle)
}

fn wire_bytes(frames: &[Vec<u8>]) -> TestResult<Vec<u8>> {
    let mut bytes = Vec::new();
    for frame in frames {
        bytes.extend_from_slice(&u32::try_from(frame.len())?.to_be_bytes());
        bytes.extend_from_slice(frame);
    }
    Ok(bytes)
}

pub(super) async fn replay_equip(
    row: &str,
    character: [u8; 16],
    id: oteryn_protocol_oteryn::GameSessionId,
    frames: Vec<Vec<u8>>,
    commands: Vec<Vec<u8>>,
    base: NonZeroU32,
    active: NonZeroU32,
) -> TestResult {
    use std::io::Write as _;

    if commands.len() != 1 {
        return Err("i05-capture-must-contain-exactly-one-command".into());
    }
    let bytes = wire_bytes(&frames)?;
    let outgoing = wire_bytes(&commands)?;
    let admission = native::Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: oteryn_protocol_oteryn::CharacterId::decode(&character)?,
        admission_material: b"offline",
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: native::CLIENT_SUPPORTED_CAPABILITIES,
        deadline: Duration::from_secs(5),
    };
    harness_support::replay_production_path(&bytes, &outgoing, admission, async |session| {
        if session.join_snapshot().game_session_id != id {
            return Err("i05-replay-session-mismatch".into());
        }
        let source = ring_custody(
            session.inventory().ok_or("i05-replay-inventory-missing")?,
            base,
            active,
            false,
        )?;
        let delta = move_ring(
            session,
            source,
            items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
        )
        .await?;
        verify_move_custody(&delta.value, base, active, true, source)?;
        Ok(())
    })
    .await?;

    let path =
        std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?).join(format!("i05-{row}.wire"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut capture = options.open(&path)?;
    use sha2::{Digest as _, Sha256};
    let mut captured = Vec::new();
    captured.extend_from_slice(&character);
    captured.extend_from_slice(id.as_bytes());
    captured.extend_from_slice(&base.get().to_be_bytes());
    captured.extend_from_slice(&active.get().to_be_bytes());
    captured.extend_from_slice(&outgoing);
    captured.extend_from_slice(&bytes);
    capture.write_all(&captured)?;
    let digest = Sha256::digest(&captured)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    evidence(&format!(
        "I05_CAPTURE row={row} frames={} session={} digest={digest} path={}",
        frames.len(),
        uuid_text(id.as_bytes()),
        path.display(),
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_rejects_inventory_event_without_reducer_update() -> TestResult {
        let (before, after, _) = ring_move()?;
        assert!(inventory_applied(Some(&after), &after));
        assert!(!inventory_applied(Some(&before), &after));
        assert!(!inventory_applied(None, &after));
        Ok(())
    }

    #[test]
    fn move_rejects_equipped_substitute_and_duplicated_source() -> TestResult {
        let (before, mut after, source) = ring_move()?;
        let base = before.entries[0].item_definition_ref;
        let active = after.equipment[0].item.item_definition_ref;
        assert_eq!(
            verify_move_custody(&after, base, active, true, source)?,
            source
        );
        after.entries = before.entries;
        assert!(verify_move_custody(&after, base, active, true, source).is_err());
        after.entries.clear();
        after.equipment[0].item.handle = items::ItemHandle::new(2).ok_or("substitute handle")?;
        assert!(verify_move_custody(&after, base, active, true, source).is_err());
        Ok(())
    }

    fn ring_move() -> TestResult<(
        items::CharacterInventory,
        items::CharacterInventory,
        items::ItemHandle,
    )> {
        let source = items::ItemHandle::MIN;
        let inactive = items::ItemEntry {
            appearance_id: 0,
            handle: source,
            item_definition_ref: NonZeroU32::new(ENERGY_RING).ok_or("base item reference")?,
            count: NonZeroU32::MIN,
            sub_type: 0,
        };
        Ok((
            items::CharacterInventory {
                entries: vec![inactive],
                ..Default::default()
            },
            items::CharacterInventory {
                equipment: vec![items::EquippedItem {
                    slot: items::EquipmentSlot::Ring,
                    item: items::ItemEntry {
                        item_definition_ref: NonZeroU32::new(ACTIVE_ENERGY_RING)
                            .ok_or("active item reference")?,
                        ..inactive
                    },
                }],
                ..Default::default()
            },
            source,
        ))
    }
}
