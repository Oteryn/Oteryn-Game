//! C02 native-client verification applies the first live ammunition debit and
//! checks its durable equipment state on a fresh admission.

use super::*;
use full_row_c02::{
    buy, clear_bow_offhand, count, durable_inventory_matches, equip, logout,
    prepare_ranged_character, reference, retreat_from_combat, walk_ranged_route,
};
use oteryn_dev_client::{DevClientSession, EntityKind, SessionEvent};
use oteryn_protocol_oteryn::{attack::AttackIntentDisposition, item_view};
use sha2::{Digest, Sha256};
use std::{io::Write, num::NonZeroU32, path::PathBuf, process::Command};

const BOW: u32 = 3350;
const ARROW: u32 = 3447;
const PROOF_RANGE: u16 = 4;

fn clear_shot(
    cells: &crate::content::NativeEntryMovementCells,
    from: TilePos,
    to: TilePos,
) -> bool {
    use crate::foundation::MovementLocalPosition;
    let position = |tile: TilePos| MovementLocalPosition {
        x: i32::from(tile.x),
        y: i32::from(tile.y),
        floor: -i16::from(tile.floor),
    };
    from.floor == to.floor
        && from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)) <= PROOF_RANGE
        && crate::durability::native_world_read::source_sight_steps(position(from), position(to))
            .is_ok_and(|steps| {
                steps.into_iter().all(|(cell, exempt)| {
                    exempt
                        || cells
                            .spell_tiles()
                            .lookup(
                                cells.scope(),
                                crate::content::LogicalCell {
                                    x: cell.x,
                                    y: cell.y,
                                    z: i32::from(cell.floor),
                                },
                            )
                            .is_ok_and(|facts| !facts.flags().block_projectile)
                })
            })
}

async fn approach_clear_shot(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    cells: &crate::content::NativeEntryMovementCells,
) -> TestResult {
    let start = tile(client.world_spatial().actor_position)?;
    let rats: Vec<_> = spawns
        .sources
        .iter()
        .flat_map(|source| {
            source.points.iter().filter_map(move |point| {
                spawns
                    .creatures
                    .get(point.creature as usize)
                    .filter(|entry| entry.key == "oteryn:creature.rat")
                    .map(|_| TilePos {
                        x: point.x,
                        y: point.y,
                        floor: source.floor,
                    })
            })
        })
        .collect();
    let path = full_row_c02::ranged_route(world, start, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|cell| !cell.protection_zone())
            && rats.iter().any(|&rat| clear_shot(cells, at, rat))
    })
    .ok_or("C02 has no route to a clear projectile ray to an authored Rat spawn")?;
    walk_ranged_route(client, world, &path).await
}

fn ammo(inventory: &item_view::CharacterInventory, arrow: NonZeroU32) -> Option<u32> {
    inventory.equipment.iter().find_map(|entry| {
        (entry.slot == item_view::EquipmentSlot::Ammo && entry.item.item_definition_ref == arrow)
            .then_some(entry.item.count.get())
    })
}

fn capture_digest(frame: &[u8]) -> String {
    Sha256::digest(frame)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

const REPLAY_TEST: &str = "qualification::client_world::client_row_c02::c02_live_ammunition_replay";

fn write_capture(
    root: &std::path::Path,
    client: &mut DevClientSession,
    debit: &[u8],
    command_id: u64,
    result_sequence: u64,
    debit_sequence: u64,
) -> TestResult<String> {
    let admission = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let session = client.session_mut();
    let metadata = format!(
        "{admission} {} {command_id} {result_sequence} {debit_sequence} {} {}",
        session.admission_generation(),
        u8::from(session.is_selected(item_view::CAPABILITY_ITEM_APPEARANCE_V1)),
        capture_digest(debit),
    );
    for (name, bytes) in [
        ("c02-debit.wire", debit),
        ("c02-admission.txt", metadata.as_bytes()),
    ] {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(name))?
            .write_all(bytes)?;
    }
    Ok(metadata)
}

fn run_replay(root: &std::path::Path, binding: &str) -> TestResult {
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", REPLAY_TEST, "--ignored", "--nocapture"])
        .env_remove("OTERYN_E2E_ROW_BATCH")
        .env("OTERYN_C02_REPLAY_DIR", root)
        .env("OTERYN_C02_REPLAY_BINDING", binding)
        .output()?;
    let stdout = String::from_utf8(output.stdout)?;
    let exact_pass = format!("test {REPLAY_TEST} ... ok");
    if !output.status.success()
        || stdout
            .lines()
            .filter(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
            .count()
            != 1
        || !stdout.lines().any(|line| line == exact_pass)
    {
        return Err(format!(
            "C02 named replay failed: {stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("c02-replay.log"))?
        .write_all(stdout.as_bytes())?;
    evidence(&stdout);
    evidence(&format!("C02_CLIENT_REPLAY status=PASS binding={binding}"));
    Ok(())
}

#[test]
#[ignore = "requires the exact live C02 capture supplied by the qualification row"]
fn c02_live_ammunition_replay() -> TestResult {
    use oteryn_protocol_oteryn::{
        Direction, MessageType, decode_state_delta, decode_wire_envelope,
    };
    if std::env::var_os("OTERYN_E2E_ROW_BATCH").is_some() {
        return Err("C02 replay requires exact test selection without OTERYN_E2E_ROW_BATCH".into());
    }
    let root = PathBuf::from(required("OTERYN_C02_REPLAY_DIR")?);
    let metadata = std::fs::read_to_string(root.join("c02-admission.txt"))?;
    if metadata != required("OTERYN_C02_REPLAY_BINDING")? {
        return Err("C02 replay binding mismatch".into());
    }
    let mut fields = metadata.split_whitespace();
    let _admission = fields.next().ok_or("C02 replay admission absent")?;
    let generation: u64 = fields
        .next()
        .ok_or("C02 replay generation absent")?
        .parse()?;
    let command_id: u64 = fields.next().ok_or("C02 replay command absent")?.parse()?;
    let result: u64 = fields.next().ok_or("C02 replay result absent")?.parse()?;
    let sequence: u64 = fields.next().ok_or("C02 replay debit absent")?.parse()?;
    let appearances = match fields.next() {
        Some("0") => false,
        Some("1") => true,
        _ => return Err("C02 replay appearance selection invalid".into()),
    };
    let digest = fields.next().ok_or("C02 replay frame digest absent")?;
    let payload = std::fs::read(root.join("c02-debit.wire"))?;
    if command_id == 0 || capture_digest(&payload) != digest {
        return Err("C02 replay frame does not match the live command capture".into());
    }
    let envelope = decode_wire_envelope(&payload)?;
    envelope.validate(Direction::ServerToClient, true)?;
    if fields.next().is_some()
        || envelope.message_type() != MessageType::StateDelta
        || envelope.connection_generation() != generation
        || envelope.server_sequence() != sequence
        || result >= sequence
    {
        return Err("C02 replay envelope mismatch".into());
    }
    let delta = decode_state_delta(envelope.payload())?;
    if delta.domain_id != item_view::STATE_DOMAIN_CHARACTER_INVENTORY
        || delta.delta_type != item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1
        || delta.base_revision.checked_add(1) != Some(delta.new_revision)
    {
        return Err("C02 replay inventory domain or revision mismatch".into());
    }
    let inventory =
        item_view::decode_character_inventory_with_appearances(delta.payload, true, appearances)
            .map_err(|error| format!("C02 replay inventory decode: {error:?}"))?;
    let rendered = oteryn_dev_client::client_ui::equipment::rows(Some(&inventory), true);
    for (slot, id, label) in [
        (
            item_view::EquipmentSlot::RightHand,
            reference(BOW)?,
            "Right",
        ),
        (item_view::EquipmentSlot::Ammo, reference(ARROW)?, "Ammo"),
    ] {
        let mut matching = rendered
            .iter()
            .filter(|entry| entry.destination == item_view::ItemMoveDestination::Equipment(slot));
        let entry = matching
            .next()
            .ok_or("C02 rendered equipment slot missing")?;
        let item = entry.item.ok_or("C02 rendered equipment item missing")?;
        let drag = entry
            .drag_item()
            .ok_or("C02 rendered slot has no usable drag source")?;
        if matching.next().is_some()
            || item.item_definition_ref != id
            || item.count.get() != 1
            || (appearances && item.appearance_id == 0)
            || drag.handle != item.handle
            || drag.count != 1
            || !drag.equipped
            || entry.text() != format!("{label}: {id} ×1")
        {
            return Err(format!("C02 rendered equipment mismatch: {entry:?}").into());
        }
    }
    Ok(())
}

async fn first_debit(
    client: &mut DevClientSession,
    expected: &item_view::CharacterInventory,
    result_sequence: u64,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    verdict::Harness::global().bounded_wait(deadline, "ammunition-debit");
    loop {
        let mut debit_sequence = None;
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event {
                if delta.server_sequence <= result_sequence
                    || &delta.value != expected
                    || debit_sequence.replace(delta.server_sequence).is_some()
                {
                    return Err(format!("C02 unexpected inventory delta: {delta:?}").into());
                }
            }
        }
        if let Some(sequence) = debit_sequence {
            return Ok(sequence);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C02 first attack emitted no inventory delta".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

async fn observe_capacity(
    client: &mut DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        let session = client.session_mut();
        let snapshot = session.admission_snapshot_sequence();
        if let Some((first, _)) = session.inventory_capacity_observations() {
            if first.server_sequence <= snapshot {
                return Err(format!("C02 capacity did not follow admission snapshot: snapshot={snapshot} capacity_sequence={}", first.server_sequence).into());
            }
            evidence(&format!(
                "C02_CAPACITY snapshot={snapshot} sequence={} capacity={:?}",
                first.server_sequence, first.value,
            ));
            return Ok(first.value);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C02 capacity baseline frame missing".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
pub(super) struct PersistedEquipment {
    slot: i16,
    instance: String,
    definition: String,
    quantity: i64,
}

pub(super) async fn persisted_equipment(
    clients: &SeamClients<'_>,
) -> TestResult<Vec<PersistedEquipment>> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT s.slot, i.item_instance_id::text AS instance,
                i.definition_production_key AS definition, i.quantity
         FROM game_character_equipment_slots s JOIN game_item_instances i USING (item_instance_id)
         WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid
           AND i.world_id=s.world_id AND i.lifecycle=1 ORDER BY s.slot",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut connection)
    .await?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let room = crate::content::qualify_selected_native_gameplay_room(
        WorldId::decode(&clients.world)?,
        native_input()?,
    )?;
    let cells = world.movement_cells(room.movement_cells())?;
    let dedicated = character_prep::dedicated_named_character(
        clients,
        "NODE_BOOT_C02_CLIENT_ACCOUNT",
        Some("Ranged Client"),
    )
    .await?;
    let clients = dedicated.clients(clients);
    if !requires_platform_grant(&clients.accounts[0]) {
        return Err(full_row_c02::PLATFORM_ADMISSION_GAP.into());
    }

    let (mut client, bow_approach) = prepare_ranged_character(
        &clients,
        "C02.client",
        "c02-sorcerer",
        "sorcerer",
        10,
        0xc2,
        (world, &metadata.npcs, BOW),
    )
    .await?;
    observe_capacity(&mut client).await?;
    buy(
        &mut client,
        world,
        &metadata.npcs,
        BOW,
        1,
        Some(bow_approach),
    )
    .await?;
    buy(&mut client, world, &metadata.npcs, ARROW, 2, None).await?;
    let equipped_session = client.join_snapshot().game_session_id;
    let bow = reference(BOW)?;
    let arrow = reference(ARROW)?;
    if count(&client, bow)? != 1 || count(&client, arrow)? != 2 {
        return Err("C02 live shop did not supply the ranged kit".into());
    }
    client.session_mut().enable_inventory_replay_capture();
    clear_bow_offhand(&mut client).await.inspect_err(|error| {
        eprintln!("C02_READ_FAILED read=\"clear offhand ITEM_MOVE\" error={error}")
    })?;
    equip(&mut client, bow, item_view::EquipmentSlot::RightHand)
        .await
        .inspect_err(|error| {
            eprintln!("C02_READ_FAILED read=\"equip bow ITEM_MOVE\" error={error}")
        })?;
    equip(&mut client, arrow, item_view::EquipmentSlot::Ammo)
        .await
        .inspect_err(|error| {
            eprintln!("C02_READ_FAILED read=\"equip arrows ITEM_MOVE\" error={error}")
        })?;
    approach_clear_shot(&mut client, world, &metadata.spawns, &cells).await?;
    let capacity_before_debit = client
        .session_mut()
        .inventory_capacity_observations()
        .ok_or("C02 pre-attack capacity missing")?
        .1
        .clone();
    let here = client.world_spatial().actor_position;
    let from = tile(here)?;
    let visible = client
        .world_entities()
        .ok_or("C02 visibility store absent")?;
    let rat = visible
        .iter()
        .filter(|entity| {
            entity.kind == EntityKind::Creature
                && tile(entity.position).is_ok_and(|to| clear_shot(&cells, from, to))
                && entity.display_name.is_some_and(|name| {
                    name.as_str()
                        .is_ok_and(|name| name.eq_ignore_ascii_case("rat"))
                })
        })
        .min_by_key(|entry| (entry.entity.identity, entry.entity.generation))
        .ok_or("C02 attack route found no Rat on a clear projectile ray")?;
    let name = rat
        .display_name
        .as_ref()
        .ok_or("Rat display name absent")?
        .as_str()
        .map_err(|error| format!("C02 Rat name is invalid: {error:?}"))?;
    let target = harness_support::exact_visible_actor(visible.iter(), rat.entity, name)?.entity;
    if client
        .inventory()
        .and_then(|inventory| ammo(inventory, arrow))
        != Some(2)
    {
        return Err("C02 ATTACK must start with two equipped arrows".into());
    }
    use oteryn_dev_client::client_runtime::{
        attack::attack_with_receipt,
        combat::{CombatCommand, CombatReport, run_combat},
        spell::SpellFeedback,
    };
    let root = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let mut expected = client
        .inventory()
        .ok_or("C02 inventory missing before attack")?
        .clone();
    let arrow_slot = expected
        .equipment
        .iter_mut()
        .find(|entry| {
            entry.slot == item_view::EquipmentSlot::Ammo && entry.item.item_definition_ref == arrow
        })
        .ok_or("C02 ammo slot missing before attack")?;
    arrow_slot.item.count = NonZeroU32::MIN;
    let (inventory_revision, container_revision, nested_revision) =
        client.session_mut().inventory_store_revisions();
    if client
        .session_mut()
        .combat_state()
        .ok_or("C02 combat state missing before attack")?
        .target
        .is_some()
    {
        return Err("C02 attack target already set".into());
    }
    client.take_events();
    drop(client.session_mut().take_duplicate_outcomes());
    drop(client.session_mut().take_inventory_replay_frame());
    let mut persisted_expected = persisted_equipment(&clients).await?;
    let arrow_instance = persisted_expected
        .iter_mut()
        .find(|row| {
            row.slot == 10 && row.definition == "oteryn:item.tibia.i3447" && row.quantity == 2
        })
        .ok_or("C02 committed ammo stack was not two arrows before attack")?;
    arrow_instance.quantity = 1;
    if !persisted_expected.iter().any(|row| {
        row.slot == 5 && row.definition == "oteryn:item.tibia.i3350" && row.quantity == 1
    }) {
        return Err("C02 committed bow was not equipped before attack".into());
    }
    client.session_mut().start_capacity_history();
    evidence(&format!(
        "C02_CAPACITY_LEDGER phase=before-arrow sequence={} capacity={:?}",
        capacity_before_debit.server_sequence, capacity_before_debit.value
    ));
    let reply = attack_with_receipt(client.session_mut(), target).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("C02 ATTACK refused: {reply:?}").into());
    }
    evidence(&format!(
        "C02_ATTACK_ACCEPTED session={:?} position={here:?} target={target:?} server_sequence={}",
        client.join_snapshot().game_session_id.as_bytes(),
        reply.result_server_sequence,
    ));
    let debit_sequence = first_debit(&mut client, &expected, reply.result_server_sequence).await?;
    let after = client
        .session_mut()
        .take_inventory_replay_frame()
        .ok_or("C02 original debit inventory envelope absent")?;
    let binding = write_capture(
        &root,
        &mut client,
        &after,
        reply.command_id,
        reply.result_server_sequence,
        debit_sequence,
    )?;
    let before_stop_sequence = client.last_server_sequence();
    if run_combat(
        client.session_mut(),
        &mut SpellFeedback::default(),
        CombatCommand::Stop,
    )
    .await?
        != CombatReport::Stop(AttackIntentDisposition::Ok)
    {
        return Err("C02 shipped stop handler refused".into());
    }
    retreat_from_combat(&mut client, world).await?;
    logout(&mut client, clients.url).await?;
    if client.inventory() != Some(&expected)
        || client.session_mut().inventory_store_revisions()
            != (
                inventory_revision
                    .checked_add(1)
                    .ok_or("C02 revision overflow")?,
                container_revision,
                nested_revision,
            )
        || !client.session_mut().take_duplicate_outcomes().is_empty()
    {
        return Err("C02 observed late or collateral item changes through logout".into());
    }
    let before = capacity_before_debit.value;
    // TibiaWiki lists an Arrow at 0.70 oz.
    const ARROW_WEIGHT: u32 = 70;
    let expected_capacity = oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
        capacity: before.capacity,
        free: before
            .free
            .checked_add(ARROW_WEIGHT)
            .ok_or("C02 capacity overflow")?,
    };
    let mut capacity_ledger = harness_support::CapacityAssertions::new(
        client.selected_capabilities(),
        before,
        u64::from(
            before
                .capacity
                .checked_sub(before.free)
                .ok_or("C02 capacity baseline overflow")?,
        ),
        capacity_before_debit.server_sequence,
    )?;
    capacity_ledger.observe_capacity(before, capacity_before_debit.server_sequence, &mut None)?;
    let mut arrow_change = Some(harness_support::CapacityChange::from_item_mutation(
        reply.command_id,
        reply.result_server_sequence,
        debit_sequence,
        -i64::from(ARROW_WEIGHT),
    )?);
    let mut capacity_publication = None;
    for frame in client.session_mut().capacity_history() {
        evidence(&format!(
            "C02_CAPACITY_LEDGER phase=after-arrow command={} debit_sequence={debit_sequence} sequence={} capacity={:?}",
            reply.command_id, frame.server_sequence, frame.value
        ));
        capacity_ledger.observe_capacity(frame.value, frame.server_sequence, &mut arrow_change)?;
        if arrow_change.is_none() {
            capacity_publication.get_or_insert(frame.server_sequence);
        }
    }
    if arrow_change.is_some() {
        return Err("C02 arrow debit did not publish its capacity change before logout".into());
    }
    drop(client);
    let mut fresh = connect_character(&clients, 0xc3, 0).await?;
    if fresh.join_snapshot().game_session_id == equipped_session
        || fresh
            .inventory()
            .and_then(|inventory| ammo(inventory, arrow))
            != Some(1)
        || !fresh
            .inventory()
            .is_some_and(|inventory| durable_inventory_matches(&expected, inventory))
        || count(&fresh, arrow)? != 1
        || count(&fresh, bow)? != 1
    {
        return Err("C02 readmission did not preserve the exact ammunition debit".into());
    }
    let persisted = persisted_equipment(&clients).await?;
    if persisted != persisted_expected {
        return Err(format!("C02 PostgreSQL item readback mismatch: expected {persisted_expected:?}, observed {persisted:?}").into());
    }
    evidence(&format!("C02_POSTGRES_EQUIPMENT {persisted:?}"));
    let capacity = observe_capacity(&mut fresh).await?;
    let committed_carried = expected_capacity
        .capacity
        .checked_sub(expected_capacity.free)
        .ok_or("C02 expected free capacity exceeds total")?;
    let snapshot = fresh.session_mut().admission_snapshot_sequence();
    let sequence = fresh
        .session_mut()
        .inventory_capacity_observations()
        .ok_or("C02 readmission capacity missing")?
        .0
        .server_sequence;
    let mut baseline = harness_support::CapacityAssertions::new(
        fresh.selected_capabilities(),
        expected_capacity,
        u64::from(committed_carried),
        snapshot
            .checked_add(1)
            .ok_or("C02 capacity sequence overflow")?,
    )?;
    baseline.observe_capacity(capacity, sequence, &mut None)?;
    fresh.session_mut().start_capacity_history();
    logout(&mut fresh, clients.url).await?;
    for frame in fresh.session_mut().capacity_history() {
        baseline.observe_capacity(frame.value, frame.server_sequence, &mut None)?;
    }
    run_replay(&root, &binding)?;
    if capacity_publication.is_none_or(|sequence| sequence > before_stop_sequence) {
        return Err(format!("C02 first capacity publication {capacity_publication:?} was not observed before STOP (last server sequence {before_stop_sequence})").into());
    }
    evidence("C02_CLIENT_CHECK attack=Ok equipped_ammo=2->1 readmission_ammo=1");
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::observe(journey(clients)).await;
    let status = match result {
        Ok(()) => "PASS".to_owned(),
        Err(error) => format!(
            "FAIL evidence={}",
            error.to_string().replace([' ', '\n', '\r'], "-")
        ),
    };
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C02.client status={status} seconds={:.3}",
        started.elapsed().as_secs_f64(),
    ));
}
