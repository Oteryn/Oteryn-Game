//! Qualifies the Energy Ring's live actor-vitals change and durable state.
use super::*;
use oteryn_dev_client::{
    DevClientSession, SessionEvent, native_session::item_movement::MoveRequest,
};
use oteryn_protocol_oteryn::{Direction, actor_spell, item_view as items, logout::LogoutResult};

const FIELD: TilePos = TilePos {
    x: 32474,
    y: 32249,
    floor: -8,
};
const APPROACH: TilePos = TilePos {
    x: FIELD.x,
    y: FIELD.y - 1,
    floor: FIELD.floor,
};
const FIELD_DAMAGE: u32 = 100;
const RING_COST: u32 = 2 * FIELD_DAMAGE;

pub(super) async fn run_packet(clients: &SeamClients<'_>) -> TestResult {
    let result = verdict::indexed_timeout(Duration::from_secs(120), async {
        journey(clients).await?;
        release_row_characters(clients).await
    })
    .await;
    let (status, detail) = match &result {
        Ok(Ok(())) => (
            "PASS",
            "durable-shielded-hit-and-original-frame-replay".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => ("FAIL", "damage-delta-timeout".to_owned()),
    };
    for row in ["I15.client", "I15.full"] {
        evidence(&format!(
            "e2e_all scenario={row} status={status} evidence={detail}"
        ));
    }
    result?
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let outcome = client.session_mut().logout().await?;
    if outcome.result != Some(LogoutResult::Accepted) {
        return Err(format!("I15 logout refused: {outcome:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let field = world
        .base()
        .tile(FIELD.x, FIELD.y, FIELD.floor)
        .ok_or("I15 native field tile missing")?;
    if field.protection_zone()
        || !(0..field.depths().iter().filter(|depth| **depth == 0).count())
            .filter_map(|ordinal| u8::try_from(ordinal).ok())
            .any(|ordinal| field.appearance(ordinal) == Some(2126))
    {
        return Err(format!("I15 expected native Energy Field 2126 at {FIELD:?}").into());
    }
    let index = provisioning::item_index()?;
    let base = provisioning::item_reference(&index, 3051)?;
    let active = provisioning::item_reference(&index, 3088)?;

    character_prep::declare_seeded(
        "I15.client",
        "level-100 knight,one Energy Ring 3051",
        "observe a full 100-point energy hit through the actor-vitals reducer",
    );
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_Q_I15_ACCOUNT").await?;
    let clients = dedicated.clients(clients);
    let mut client = connect_character(&clients, 0xb2, 0).await?;
    let seed_session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(seed_session.as_bytes()),
        "--profile",
        "i15-build".into(),
    )
    .await?;
    evidence("FIXTURE row=I15.client profile=i15-build vocation=knight level=100");
    character_prep::grant_item(&client, 3051, 1).await?;
    evidence("FIXTURE row=I15.client grant=3051 count=1");
    logout(&mut client).await?;
    drop(client);

    let mut client = connect_character(&clients, 0xb2, 0).await?;
    if seed_session == client.join_snapshot().game_session_id {
        return Err("I15 fixture read reused the preparation session".into());
    }
    let initial = *client.actor_vitals().ok_or("I15 admission vitals absent")?;
    if (initial.max_health, initial.max_mana) != (1565, 550) {
        return Err(
            format!("I15 expected level-100 knight vitals 1565/550, got {initial:?}").into(),
        );
    }
    let inventory = client.inventory().ok_or("I15 inventory absent")?;
    let rings: Vec<_> = inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == base)
        .collect();
    let [ring] = rings.as_slice() else {
        return Err("I15 expected exactly one carried Energy Ring 3051".into());
    };
    if ring.count.get() != 1
        || inventory
            .equipment
            .iter()
            .any(|entry| entry.slot == items::EquipmentSlot::Ring)
    {
        return Err("I15 expected one inactive Energy Ring 3051 and an empty Ring slot".into());
    }
    let source = ring.handle;
    let moved = client
        .session_mut()
        .move_item_counted(MoveRequest {
            source,
            destination: items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
            count: None,
        })
        .await
        .map_err(|error| format!("I15 equip command failed: {error}"))?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("I15 equip refused: {moved:?}").into());
    }
    let session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    drop(client);

    let mut client = connect_character(&clients, 0xb2, 0).await?;
    if session == client.join_snapshot().game_session_id {
        return Err("I15 equipment read reused the equip session".into());
    }
    assert_active_ring(client.inventory(), base, active)?;
    let capacity_before_hit = admission_capacity(&mut client).await?;

    let start = tile(client.world_spatial().actor_position)?;
    let navigation_world = world.clone();
    let path = route_work(&mut client, move || {
        find_route(
            start,
            |at| at == APPROACH,
            |at, direction| destination(&navigation_world, at, direction).filter(|landing| *landing != FIELD),
        )
        .map_err(|visited| {
            format!(
                "I15 no route to the staged field approach {APPROACH:?} from {start:?}; visited={visited}"
            )
        })
    })
    .await?;
    if path.is_empty() {
        return Err("I15 fresh admission already on the staged field approach".into());
    }
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        step(&mut client, world, from, direction).await?;
    }
    reject_item_changes(client.take_events())?;
    let inventory_before_hit = client
        .inventory()
        .ok_or("I15 pre-hit inventory absent")?
        .clone();
    let before = *client.actor_vitals().ok_or("I15 pre-hit vitals absent")?;
    let expected_mana = before
        .mana
        .checked_sub(RING_COST)
        .ok_or("I15 insufficient pre-hit mana")?;
    let from = tile(client.world_spatial().actor_position)?;
    if from != APPROACH || destination(world, from, StepDirection::South) != Some(FIELD) {
        return Err(format!(
            "I15 south STEP from the staged approach {from:?} does not land on {FIELD:?}"
        )
        .into());
    }
    let (generation, base_revision) = client.session_mut().arm_actor_vitals_capture();
    let sequence = step(&mut client, world, from, StepDirection::South).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let after = loop {
        let mut vitals = None;
        for event in client.take_events() {
            match event {
                SessionEvent::ActorVitals(delta) => {
                    if delta.server_sequence <= sequence
                        || delta.value.health != before.health
                        || delta.value.mana != expected_mana
                        || vitals.replace(delta).is_some()
                    {
                        return Err(format!("I15 unexpected or duplicate field vitals after step sequence {sequence}").into());
                    }
                }
                other => reject_item_changes([other])?,
            }
        }
        if let Some(delta) = vitals {
            break delta;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("I15 native Energy Field step emitted no ActorVitals delta".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };

    let frame = client
        .session_mut()
        .take_actor_vitals_capture()
        .ok_or("I15 original actor-vitals envelope missing")?;
    if client.inventory() != Some(&inventory_before_hit) {
        return Err("I15 field hit changed inventory".into());
    }
    let hit_session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    for event in client.take_events() {
        if matches!(event, SessionEvent::ActorVitals(_)) {
            return Err("I15 late actor-vitals frame before logout reply".into());
        }
        reject_item_changes([event])?;
    }
    drop(client);

    let mut client = connect_character(&clients, 0xb2, 0).await?;
    assert_active_ring(client.inventory(), base, active)?;
    let capacity_after_hit = admission_capacity(&mut client).await?;
    if capacity_after_hit != capacity_before_hit {
        return Err(format!("I15 capacity changed across the field hit: {capacity_before_hit:?} -> {capacity_after_hit:?}").into());
    }
    let durable_position = tile(client.world_spatial().actor_position)?;
    let durable_vitals = client
        .actor_vitals()
        .ok_or("I15 post-hit relog vitals absent")?;
    if hit_session == client.join_snapshot().game_session_id
        || durable_position != FIELD
        || (durable_vitals.health, durable_vitals.mana) != (after.value.health, after.value.mana)
    {
        return Err(format!(
            "I15 post-hit relog expected position={FIELD:?} health={} mana={}, got position={durable_position:?} vitals={durable_vitals:?}",
            after.value.health, after.value.mana,
        )
        .into());
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let persisted: (i32, i32, i16, Option<i32>, Option<i32>) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor, health, mana
         FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    let expected_persisted = (
        i32::from(FIELD.x),
        i32::from(FIELD.y),
        -i16::from(FIELD.floor),
        Some(i32::try_from(before.health)?),
        Some(i32::try_from(expected_mana)?),
    );
    if persisted != expected_persisted {
        return Err(format!(
            "I15 durable field state expected {expected_persisted:?}, got {persisted:?}"
        )
        .into());
    }
    logout(&mut client).await?;
    let capture_directory = required("E2E_ALL_CAPTURE_DIR")?;
    let capture_file = Path::new(&capture_directory).join(format!(
        "i15-{}-{}.bin",
        uuid_text(hit_session.as_bytes()),
        after.server_sequence,
    ));
    {
        use std::io::Write;
        std::fs::File::create_new(&capture_file)?.write_all(&frame)?;
    }
    let original = std::fs::read(&capture_file)?;
    let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&original)?;
    envelope.validate(Direction::ServerToClient, true)?;
    if envelope.message_type() != MessageType::StateDelta
        || envelope.connection_generation() != generation
        || envelope.server_sequence() != after.server_sequence
        || envelope.server_sequence() <= sequence
    {
        return Err("I15 replay envelope does not match the live hit".into());
    }
    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
    let replayed = actor_spell::decode_actor_vitals(delta.payload)
        .map_err(|error| format!("I15 replay vitals: {error:?}"))?;
    if delta.domain_id != actor_spell::STATE_DOMAIN_ACTOR_VITALS
        || delta.delta_type != actor_spell::DELTA_TYPE_ACTOR_VITALS_V1
        || delta.base_revision != base_revision
        || delta.new_revision != after.new_revision
        || replayed != after.value
        || (replayed.health, replayed.mana) != (before.health, expected_mana)
    {
        return Err("I15 replay did not reproduce the exact shielded hit".into());
    }
    evidence(&format!(
        "i15_replay session={} sequence={} status=PASS",
        uuid_text(hit_session.as_bytes()),
        after.server_sequence
    ));
    Ok(())
}

fn assert_active_ring(
    inventory: Option<&items::CharacterInventory>,
    base: std::num::NonZeroU32,
    active: std::num::NonZeroU32,
) -> TestResult {
    let inventory = inventory.ok_or("I15 relog inventory absent")?;
    let equipped: Vec<_> = inventory
        .equipment
        .iter()
        .filter(|entry| entry.slot == items::EquipmentSlot::Ring)
        .collect();
    if !matches!(equipped.as_slice(), [entry]
        if entry.item.item_definition_ref == active
            && entry.item.appearance_id == 3088
            && entry.item.count.get() == 1)
        || inventory
            .entries
            .iter()
            .any(|entry| entry.item_definition_ref == base || entry.item_definition_ref == active)
    {
        return Err("I15 expected exactly one active Energy Ring 3088 on fresh admission".into());
    }
    Ok(())
}

async fn admission_capacity(
    client: &mut DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity> {
    // Complete the admission publication before issuing a movement command.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut baseline = None;
    loop {
        for event in client.take_events() {
            match event {
                SessionEvent::InventoryCapacity(delta) if baseline.is_none() => {
                    baseline = Some(delta.value);
                }
                event => reject_item_changes([event])?,
            }
        }
        if let Some(capacity) = baseline {
            return Ok(capacity);
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("I15 admission capacity was not published before movement".into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(50)))
            .await?;
    }
}

fn reject_item_changes(events: impl IntoIterator<Item = SessionEvent>) -> TestResult {
    for event in events {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::InventoryCapacity(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
        ) {
            return Err(format!("I15 unexpected item-domain frame: {event:?}").into());
        }
    }
    Ok(())
}

async fn step(
    client: &mut DevClientSession,
    world: &BundleWorld,
    from: TilePos,
    direction: StepDirection,
) -> TestResult<u64> {
    let expected = destination(world, from, direction).ok_or("I15 step has no pinned landing")?;
    let outcome = client.step(direction).await?;
    if outcome.disposition != StepDisposition::Moved
        || outcome.world_spatial_delta.is_none()
        || tile(client.world_spatial().actor_position)? != expected
    {
        return Err(format!(
            "I15 step {direction:?} from {from:?} toward {expected:?}: {outcome:?}, refusal={:?}",
            client.session_mut().last_refusal_detail()
        )
        .into());
    }
    client
        .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
        .await?;
    Ok(outcome.result_server_sequence)
}

#[test]
fn i15_durable_ring_rejects_missing_inactive_and_duplicate_equipment() -> TestResult {
    let base = 3051u32.try_into()?;
    let active = 3088u32.try_into()?;
    let mut inventory = items::CharacterInventory::default();
    assert!(assert_active_ring(Some(&inventory), base, active).is_err());
    inventory.equipment.push(items::EquippedItem {
        slot: items::EquipmentSlot::Ring,
        item: items::ItemEntry {
            appearance_id: 3051,
            handle: 1u64.try_into()?,
            item_definition_ref: base,
            count: 1u32.try_into()?,
            sub_type: 0,
        },
    });
    assert!(assert_active_ring(Some(&inventory), base, active).is_err());
    inventory.equipment[0].item.item_definition_ref = active;
    inventory.equipment[0].item.appearance_id = 3088;
    assert_active_ring(Some(&inventory), base, active)?;
    inventory.entries.push(inventory.equipment[0].item);
    assert!(assert_active_ring(Some(&inventory), base, active).is_err());
    inventory.entries.clear();
    inventory.equipment.push(inventory.equipment[0]);
    assert!(assert_active_ring(Some(&inventory), base, active).is_err());
    Ok(())
}
