use super::{
    Dependencies, TestResult,
    death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin},
    e2e_eqp_wire::{
        Replay, assert_no_result, disconnected, lose_container_commit_ack, publish_loss,
        read_inventory_snapshot, read_result, read_snapshot_body, send_command, signed_successor,
    },
    fixture::{Harness, debug, id},
    house_transfer_fixtures::RecoverySource,
    item_look_fixtures::seed_main_backpack,
    kill_reward_e2e_fixtures::scenario_thread,
    prepare_current_session,
};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted},
    tcp_tls::read_frame,
};
use oteryn_protocol_oteryn::{self as wire, CommandStatus, MessageType, item_view::*};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

tokio::task_local! { static RECORD_DRAG: (); }

const GROUND: WorldTilePosition = WorldTilePosition {
    x: 6,
    y: 0,
    floor: 7,
};

const BAG: &str = "oteryn:item.tibia.i2854";
const SWORD: &str = "oteryn:item.tibia.i3264";
const TWO_HANDED: &str = "oteryn:item.tibia.i3321";
const SHIELD: &str = "oteryn:item.tibia.i3412";
const GATED_WEAPON: &str = "oteryn:item.tibia.i3281";
const VOCATION_ARMOR: &str = "oteryn:item.tibia.i3360";
const AMMUNITION: &str = "oteryn:item.tibia.i3447";
const OTHER_SWORD: &str = "oteryn:item.tibia.i3274";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Drag,
    DirectDrop,
    EquipLostAck,
    DropLostAck,
    Refusals,
    Parity,
    StaleUnequip,
}

#[test]
fn dragging_a_sword_equips_unequips_and_places_it_on_the_ground() -> TestResult {
    run(
        Case::Drag,
        "dragging_a_sword_equips_unequips_and_places_it_on_the_ground",
    )
}

#[test]
fn dragging_an_equipped_sword_directly_to_ground_transfers_its_custody() -> TestResult {
    run(
        Case::DirectDrop,
        "dragging_an_equipped_sword_directly_to_ground_transfers_its_custody",
    )
}

#[test]
fn reconnect_replays_drag_equip_after_its_commit_ack_is_lost() -> TestResult {
    run(
        Case::EquipLostAck,
        "reconnect_replays_drag_equip_after_its_commit_ack_is_lost",
    )
}

#[test]
fn reconnect_replays_ground_drop_after_its_commit_ack_is_lost() -> TestResult {
    run(
        Case::DropLostAck,
        "reconnect_replays_ground_drop_after_its_commit_ack_is_lost",
    )
}

#[test]
fn invalid_equipment_moves_return_precise_refusals_without_changing_custody_or_effects()
-> TestResult {
    run(
        Case::Refusals,
        "invalid_equipment_moves_return_precise_refusals_without_changing_custody_or_effects",
    )
}

#[test]
fn equipment_reserves_both_hands_moves_whole_ammunition_and_returns_the_displaced_sword()
-> TestResult {
    run(
        Case::Parity,
        "equipment_reserves_both_hands_moves_whole_ammunition_and_returns_the_displaced_sword",
    )
}

#[test]
fn a_predecessor_generation_cannot_unequip_after_relogin() -> TestResult {
    run(
        Case::StaleUnequip,
        "a_predecessor_generation_cannot_unequip_after_relogin",
    )
}

fn run(case: Case, name: &str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        tokio::time::timeout(Duration::from_secs(120), exercise(admin, case)).await?
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(admin: String, case: Case) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "f_add0012_drag", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = {
        let _boot = h.root.boot_pass_deadline(Duration::from_secs(15));
        h.root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?
    };
    let recovery = RecoverySource::start(&h).await?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native item content")?;
    let index = native.item_index().ok_or("item index")?;
    let definition = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let sword = definition(SWORD).ok_or("sword definition")?;
    let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
        (BAG, definition(BAG).ok_or("bag definition")?.get() - 1),
        (SWORD, sword.get() - 1),
    );
    let ground = GROUND;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let frame = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let runtime_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        frame,
        room.map_revision_digest(),
        (ground.x, ground.y, ground.floor),
    );
    let deps = Dependencies::with_content(
        runtime_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let map = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 6,
                y: 0,
                floor: -7,
            },
        },
        world,
        deps.admitted.channel_id,
        |key| {
            let policy = native.item_policy(key, "definition-r1")?.record();
            let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical
            else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: definition(key)?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: physical.pickupable == crate::content::ReferenceItemField::Known(true),
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.movement_cells = (&cells).into();
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    deps.initialize(&owner).await;
    let mut admitted = deps.admitted;
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    admitted.item_fence = Some(
        current_fence(&owner, admitted.game_session_id)
            .await?
            .item_fence(),
    );
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 12, 14, 18],
    )
    .ok_or("equip and bundle-map capabilities")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let mut refusal_entries = [(BAG, 1); 20];
    refusal_entries[..7].copy_from_slice(&[
        (SWORD, 1),
        (TWO_HANDED, 1),
        (SHIELD, 1),
        (GATED_WEAPON, 1),
        (AMMUNITION, 37),
        (AMMUNITION, 12),
        (VOCATION_ARMOR, 1),
    ]);
    let entries: &[(&str, i64)] = match case {
        Case::Refusals => &refusal_entries,
        Case::Parity => &[
            (TWO_HANDED, 1),
            (SHIELD, 1),
            (AMMUNITION, 37),
            (SWORD, 1),
            (OTHER_SWORD, 1),
        ],
        _ => &[(SWORD, 1)],
    };
    seed_main_backpack(&h, entries).await?;

    match case {
        Case::Drag | Case::DirectDrop => {
            let scenario = drag(
                &h,
                &owner,
                admitted,
                sword,
                ground,
                case == Case::DirectDrop,
            );
            if case == Case::Drag {
                RECORD_DRAG.scope((), scenario).await?;
            } else {
                scenario.await?;
            }
        }
        Case::EquipLostAck | Case::DropLostAck => {
            let destination = if case == Case::EquipLostAck {
                ItemMoveDestination::Equipment(EquipmentSlot::RightHand)
            } else {
                ItemMoveDestination::Ground(ground)
            };
            lost_ack(&h, &owner, admitted, sword, destination).await?;
        }
        Case::StaleUnequip => stale_unequip(&h, &owner, admitted, sword).await?,
        Case::Refusals | Case::Parity => {
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let serving = async {
                let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                drop(server);
                disconnected(end, "equipment behaviour")
            };
            let driving = async {
                let generation = admitted.continuity.connection_generation;
                let ordinal = admitted.continuity.next_command_id;
                let inventory = read_inventory_snapshot(&mut client, generation).await?;
                let reference = |key| definition(key).ok_or("fixture item definition");
                if case == Case::Refusals {
                    refusals(
                        &mut client,
                        &h.pool,
                        (generation, ordinal),
                        inventory,
                        [
                            sword,
                            reference(TWO_HANDED)?,
                            reference(SHIELD)?,
                            reference(GATED_WEAPON)?,
                            reference(VOCATION_ARMOR)?,
                            reference(AMMUNITION)?,
                        ],
                        ground,
                    )
                    .await?;
                } else {
                    parity(
                        &mut client,
                        &h.pool,
                        (generation, ordinal),
                        inventory,
                        [
                            reference(TWO_HANDED)?,
                            reference(SHIELD)?,
                            reference(AMMUNITION)?,
                            sword,
                            reference(OTHER_SWORD)?,
                        ],
                    )
                    .await?;
                }
                client.shutdown().await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            tokio::try_join!(serving, driving)?;
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn drag(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    sword: std::num::NonZeroU32,
    ground: WorldTilePosition,
    direct_drop: bool,
) -> TestResult {
    let generation = admitted.continuity.connection_generation;
    let first = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        disconnected(end, "drag")
    };
    let driving = async {
        let body = read_snapshot_body(&mut client, generation).await?;
        record_drag("snapshot".into(), &body)?;
        let domains = wire::decode_snapshot_body(&body)?;
        let inv = domains
            .iter()
            .find(|domain| domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY)
            .ok_or("inventory domain")?;
        let mut inventory =
            decode_character_inventory_with_equip_drop(inv.payload, true).map_err(debug)?;
        let map = domains
            .iter()
            .find(|domain| domain.domain_id == wire::world_map::STATE_DOMAIN_WORLD_MAP_VIEW)
            .ok_or("map domain")?;
        let map = wire::world_map::decode_world_map_snapshot(map.payload).map_err(debug)?;
        let [carried] = inventory.entries.as_slice() else {
            return Err("expected one carried sword".into());
        };
        assert_eq!(carried.item_definition_ref, sword);
        assert!(inventory.equipment.is_empty());
        let hand = ItemMoveDestination::Equipment(EquipmentSlot::RightHand);
        let moves = if direct_drop {
            vec![
                (hand, (0, 1, 0, 1, 0)),
                (ItemMoveDestination::Ground(ground), (0, 0, 1, 1, 1)),
            ]
        } else {
            vec![
                (hand, (0, 1, 0, 1, 0)),
                (ItemMoveDestination::MainBackpack, (1, 0, 0, 2, 0)),
                (ItemMoveDestination::Ground(ground), (0, 0, 1, 2, 1)),
            ]
        };
        for (offset, (destination, placement)) in moves.into_iter().enumerate() {
            let item = inventory
                .entries
                .first()
                .or_else(|| inventory.equipment.first().map(|slot| &slot.item))
                .ok_or("visible sword")?;
            let intent = ItemMoveIntent {
                source: item.handle,
                destination,
            };
            inventory = exchange(
                &mut client,
                generation,
                first + u64::try_from(offset)?,
                &intent,
            )
            .await?;
            assert_eq!(
                durable(&h.pool).await?,
                placement,
                "custody and receipts after {destination:?}"
            );
            assert_eq!(inventory.entries.len(), placement.0 as usize);
            assert_eq!(inventory.equipment.len(), placement.1 as usize);
            for entry in &inventory.entries {
                assert_eq!((entry.item_definition_ref, entry.count.get()), (sword, 1));
            }
            for entry in &inventory.equipment {
                assert_eq!(
                    (
                        entry.slot,
                        entry.item.item_definition_ref,
                        entry.item.count.get()
                    ),
                    (EquipmentSlot::RightHand, sword, 1)
                );
            }
        }
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = wire::decode_state_delta(envelope.payload())?;
            if delta.domain_id != wire::world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                continue;
            }
            let map_delta = wire::world_map::decode_world_map_delta(&map.header, delta.payload)
                .map_err(debug)?;
            let dropped = map_delta
                .tiles
                .iter()
                .filter(|tile| {
                    (tile.position.x, tile.position.y, tile.position.floor)
                        == (ground.x, ground.y, ground.floor)
                })
                .flat_map(|tile| &tile.items)
                .filter(|item| {
                    item.definition == wire::world_map::MapDefinition::Item(sword)
                        && matches!(item.origin, wire::world_map::MapOrigin::Handle(_))
                })
                .collect::<Vec<_>>();
            if let [item] = dropped.as_slice() {
                assert_eq!(item.count, 1);
                record_drag("map".into(), delta.payload)?;
                break;
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, ()) = tokio::try_join!(serving, driving)?;
    assert_eq!(
        end.continuity.next_command_id,
        first + if direct_drop { 2 } else { 3 }
    );
    Ok(())
}

async fn lost_ack(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    sword: std::num::NonZeroU32,
    destination: ItemMoveDestination,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let generation = admitted.continuity.connection_generation;
    let ordinal = admitted.continuity.next_command_id;
    let equip = matches!(destination, ItemMoveDestination::Equipment(_));
    let before = durable(&h.pool).await?;
    assert_eq!(before, (1, 0, 0, 0, 0));

    let serving = async {
        let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let (end, fault) = if equip {
            crate::durability::character_equipment::with_lost_equipment_move_ack(serve).await
        } else {
            lose_container_commit_ack(&h.pool, serve).await?
        };
        drop(server);
        assert!(fault, "the command's COMMIT acknowledgement was lost");
        disconnected(end, "original move")
    };
    let driving = async {
        let snapshot = read_inventory_snapshot(&mut client, generation).await?;
        let [item] = snapshot.entries.as_slice() else {
            return Err("expected one carried sword before fault".into());
        };
        assert_eq!(item.item_definition_ref, sword);
        let payload = request(&ItemMoveIntent {
            source: item.handle,
            destination,
        })?;
        send_command(
            &mut client,
            generation,
            ordinal,
            COMMAND_TYPE_ITEM_MOVE_INTENT,
            &payload,
        )
        .await?;
        assert_no_result(&mut client, ordinal).await?;
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let (lost, payload) = tokio::try_join!(serving, driving)?;
    let committed = durable(&h.pool).await?;
    assert_eq!(
        committed,
        if equip {
            (0, 1, 0, 1, 0)
        } else {
            (0, 0, 1, 0, 1)
        }
    );
    let settled = refusal_state(&h.pool).await?;
    publish_loss(owner, lost).await?;
    let token = RecoverySource::token(72)?;
    let original = Replay {
        ordinal,
        kind: COMMAND_TYPE_ITEM_MOVE_INTENT,
        payload: &payload,
        target: None,
    };
    let (_, inventory, reply) =
        signed_successor(&h.pool, owner, lost, (72, &token), &original).await?;
    assert_eq!(
        reply,
        encode_item_move_result(ItemMoveOutcome::Moved).map_err(debug)?
    );
    assert!(inventory.entries.is_empty());
    assert_eq!(inventory.equipment.len(), usize::from(equip));
    for entry in inventory.equipment {
        assert_eq!(
            (entry.slot, entry.item.item_definition_ref),
            (EquipmentSlot::RightHand, sword)
        );
    }
    assert_eq!(
        durable(&h.pool).await?,
        committed,
        "replay must leave the single transfer and receipt intact"
    );
    assert_eq!(
        refusal_state(&h.pool).await?,
        settled,
        "replayed move changed equipment effects or item value"
    );
    Ok(())
}

async fn durable(pool: &sqlx::PgPool) -> TestResult<(i64, i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
            (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id = sword.item_instance_id),
            (SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id = sword.item_instance_id AND slot = 5),
            (SELECT count(*) FROM game_item_ground_locations WHERE item_instance_id = sword.item_instance_id AND spatial_position = $2),
            (SELECT count(*) FROM game_character_equipment_receipts WHERE item_instance_id = sword.item_instance_id),
            (SELECT count(*) FROM game_item_loop_move_lines JOIN game_item_loop_move_receipts USING(transaction_id)
              WHERE item_instance_id = sword.item_instance_id AND from_kind = 1 AND to_kind = 3 AND to_spatial_position = $2
                AND operation = 4 AND line_count = 1 AND quantity_before = 1 AND quantity_after = 1)
         FROM game_item_instances sword WHERE item_instance_id = encode($1,'hex')::uuid
           AND quantity = 1 AND lifecycle = 1",
    )
    .bind(id(71).as_slice())
    .bind([
        GROUND.x.to_be_bytes().as_slice(),
        GROUND.y.to_be_bytes().as_slice(),
        (-GROUND.floor).to_be_bytes().as_slice(),
    ].concat())
    .fetch_one(pool)
    .await?)
}

async fn exchange(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    intent: &ItemMoveIntent,
) -> TestResult<CharacterInventory> {
    let payload = request(intent)?;
    assert_eq!(COMMAND_TYPE_ITEM_MOVE_INTENT, 9);
    send_command(
        client,
        generation,
        ordinal,
        COMMAND_TYPE_ITEM_MOVE_INTENT,
        &payload,
    )
    .await?;
    let mut replied = false;
    let mut inventory = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        assert_eq!(envelope.connection_generation(), generation);
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = wire::decode_command_result(envelope.payload())?;
                assert_eq!(
                    (result.command_id, result.status),
                    (ordinal, CommandStatus::Accepted)
                );
                assert_eq!(
                    result.payload,
                    encode_item_move_result(ItemMoveOutcome::Moved).map_err(debug)?,
                    "{intent:?}"
                );
                record_drag(format!("reply-{ordinal}"), result.payload)?;
                replied = true;
            }
            MessageType::StateDelta => {
                let delta = wire::decode_state_delta(envelope.payload())?;
                if delta.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                    record_drag(format!("inventory-{ordinal}"), delta.payload)?;
                    inventory = Some(
                        decode_character_inventory_with_equip_drop(delta.payload, true)
                            .map_err(debug)?,
                    );
                }
            }
            _ => {}
        }
        if replied && let Some(inventory) = inventory.take() {
            return Ok(inventory);
        }
    }
}

fn request(intent: &ItemMoveIntent) -> TestResult<Vec<u8>> {
    Ok(encode_item_move_intent_for(
        intent,
        ItemMoveSelection {
            equip_drop: true,
            ..Default::default()
        },
    )
    .map_err(debug)?)
}

fn carried(
    inventory: &CharacterInventory,
    definition: std::num::NonZeroU32,
) -> TestResult<ItemEntry> {
    inventory
        .entries
        .iter()
        .copied()
        .find(|item| item.item_definition_ref == definition)
        .ok_or_else(|| format!("missing carried definition {definition}").into())
}

async fn refuse(
    client: &mut DuplexStream,
    (generation, ordinal): (u64, u64),
    source: ItemHandle,
    destination: ItemMoveDestination,
    expected: ItemMoveOutcome,
) -> TestResult {
    let payload = request(&ItemMoveIntent {
        source,
        destination,
    })?;
    send_command(
        client,
        generation,
        ordinal,
        COMMAND_TYPE_ITEM_MOVE_INTENT,
        &payload,
    )
    .await?;
    let reply = read_result(client, generation, ordinal, CommandStatus::Accepted).await?;
    assert_eq!(
        decode_item_move_result_with_equip_drop(&reply, true).map_err(debug)?,
        expected,
        "command {ordinal} moving handle {source} to {destination:?}"
    );
    Ok(())
}

async fn refusals(
    client: &mut DuplexStream,
    pool: &sqlx::PgPool,
    (generation, ordinal): (u64, u64),
    inventory: CharacterInventory,
    [sword, two_handed, shield, gated, vocation_armor, ammo]: [std::num::NonZeroU32; 6],
    ground: WorldTilePosition,
) -> TestResult {
    use EquipmentSlot::{Armor, Head, LeftHand, RightHand};
    use ItemMoveDestination::Equipment;
    let baseline = exchange(
        client,
        generation,
        ordinal,
        &ItemMoveIntent {
            source: carried(&inventory, shield)?.handle,
            destination: Equipment(LeftHand),
        },
    )
    .await?;
    let [equipped] = baseline.equipment.as_slice() else {
        return Err("expected the shield alone equipped".into());
    };
    assert_eq!(equipped.slot, LeftHand);
    assert_eq!(equipped.item.item_definition_ref, shield);
    let before = refusal_state(pool).await?;
    let far = WorldTilePosition {
        x: ground.x + 5,
        ..ground
    };
    for (index, (source, destination, outcome)) in [
        (
            carried(&baseline, sword)?.handle,
            Equipment(Head),
            ItemMoveOutcome::SlotMismatch,
        ),
        (
            carried(&baseline, gated)?.handle,
            Equipment(RightHand),
            ItemMoveOutcome::RequirementNotMet,
        ),
        (
            carried(&baseline, vocation_armor)?.handle,
            Equipment(Armor),
            ItemMoveOutcome::RequirementNotMet,
        ),
        (
            carried(&baseline, two_handed)?.handle,
            Equipment(RightHand),
            ItemMoveOutcome::SlotMismatch,
        ),
        (
            ItemHandle::MAX,
            Equipment(RightHand),
            ItemMoveOutcome::Stale,
        ),
        (
            carried(&baseline, sword)?.handle,
            ItemMoveDestination::Ground(far),
            ItemMoveOutcome::TooFar,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        refuse(
            client,
            (generation, ordinal + 1 + u64::try_from(index)?),
            source,
            destination,
            outcome,
        )
        .await?;
        assert_eq!(
            refusal_state(pool).await?,
            before,
            "refused {destination:?} changed custody or equipment effects"
        );
    }
    let equipped_ammo = exchange(
        client,
        generation,
        ordinal + 7,
        &ItemMoveIntent {
            source: baseline
                .entries
                .iter()
                .find(|item| item.item_definition_ref == ammo && item.count.get() == 37)
                .ok_or("37 ammunition units")?
                .handle,
            destination: Equipment(EquipmentSlot::Ammo),
        },
    )
    .await?;
    let before = refusal_state(pool).await?;
    refuse(
        client,
        (generation, ordinal + 8),
        carried(&equipped_ammo, ammo)?.handle,
        Equipment(EquipmentSlot::Ammo),
        ItemMoveOutcome::Rejected,
    )
    .await?;
    assert_eq!(
        refusal_state(pool).await?,
        before,
        "same ammunition could not replace the occupied slot"
    );
    let ammo_slot = equipped_ammo
        .equipment
        .iter()
        .find(|entry| entry.slot == EquipmentSlot::Ammo)
        .ok_or("equipped ammunition")?;
    assert_eq!(ammo_slot.item.count.get(), 37);
    let stocked = exchange(
        client,
        generation,
        ordinal + 9,
        &ItemMoveIntent {
            source: ammo_slot.item.handle,
            destination: ItemMoveDestination::MainBackpack,
        },
    )
    .await?;
    assert_eq!(stocked.equipment.as_slice(), [*equipped]);
    // Fill the slot freed by equipping the shield, using the same fixture-only
    // insert convention as seed_main_backpack.
    let mut fixture = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *fixture)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_instances
           (item_instance_id, world_id, definition_family, definition_production_key,
            definition_revision_ref, quantity, lifecycle, minted_transaction_id)
         SELECT encode($1,'hex')::uuid, world_id, definition_family, definition_production_key,
                definition_revision_ref, 1, lifecycle, minted_transaction_id
         FROM game_item_instances WHERE item_instance_id = encode($2,'hex')::uuid",
    )
    .bind(id(91).as_slice())
    .bind(id(70).as_slice())
    .execute(&mut *fixture)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_container_entries
          (character_id, world_id, parent_item_instance_id, item_instance_id, placement_ordinal, placed_transaction_id)
         SELECT character_id, world_id, parent_item_instance_id, encode($1,'hex')::uuid, 22, placed_transaction_id
         FROM game_item_container_entries WHERE item_instance_id = encode($2,'hex')::uuid",
    ).bind(id(91).as_slice()).bind(id(71).as_slice()).execute(&mut *fixture).await?;
    fixture.commit().await?;
    let occupied: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries")
        .fetch_one(pool)
        .await?;
    assert_eq!(occupied, 20);
    let before = refusal_state(pool).await?;
    refuse(
        client,
        (generation, ordinal + 10),
        equipped.item.handle,
        ItemMoveDestination::MainBackpack,
        ItemMoveOutcome::NoRoom,
    )
    .await?;
    assert_eq!(
        refusal_state(pool).await?,
        before,
        "failed unequip changed a full bag or its shield"
    );
    Ok(())
}

async fn refusal_state(pool: &sqlx::PgPool) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object(
          'items', (SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i),
          'bag', (SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id) FROM game_item_container_entries e),
          'slots', (SELECT jsonb_agg(to_jsonb(s) ORDER BY slot) FROM game_character_equipment_slots s),
          'ground', (SELECT jsonb_agg(to_jsonb(g) ORDER BY item_instance_id) FROM game_item_ground_locations g),
          'equipment_state', (SELECT jsonb_agg(to_jsonb(e) ORDER BY character_id) FROM game_character_equipment_state e),
          'equipment_receipts', (SELECT count(*) FROM game_character_equipment_receipts),
          'effect_events', (SELECT count(*) FROM game_character_equipment_audit_outbox),
          'drop_receipts', (SELECT count(*) FROM game_item_loop_move_receipts),
          'bank', (SELECT jsonb_agg(to_jsonb(b) ORDER BY account_id, world_id) FROM game_account_bank_balances b),
          'item_audits', (SELECT count(*) FROM game_item_audit_outbox))",
    ).fetch_one(pool).await?)
}

async fn parity(
    client: &mut DuplexStream,
    pool: &sqlx::PgPool,
    (generation, ordinal): (u64, u64),
    mut inventory: CharacterInventory,
    [two_handed, shield, ammo, sword, other_sword]: [std::num::NonZeroU32; 5],
) -> TestResult {
    use EquipmentSlot::{Ammo, LeftHand, RightHand};
    use ItemMoveDestination::{Equipment, MainBackpack};
    let actions = [
        // Crystal 201189f8 src/creatures/players/player.cpp:4720-4730 reserves the other hand.
        // The donor names the weapon hand LEFT. The Oteryn wire names that role RightHand.
        (
            two_handed,
            Equipment(RightHand),
            vec![(RightHand, two_handed, 1)],
        ),
        (two_handed, MainBackpack, vec![]),
        // Crystal 201189f8 src/creatures/players/player.cpp:4796 permits ammunition here.
        (ammo, Equipment(Ammo), vec![(Ammo, ammo, 37)]),
        (
            sword,
            Equipment(RightHand),
            vec![(RightHand, sword, 1), (Ammo, ammo, 37)],
        ),
        // Crystal 201189f8 src/creatures/players/player.cpp:4821 requires an exchange.
        // src/game/game.cpp:2317 returns the displaced item to the source container.
        (
            other_sword,
            Equipment(RightHand),
            vec![(RightHand, other_sword, 1), (Ammo, ammo, 37)],
        ),
    ];
    let mut command = ordinal;
    let mut destination_ordinal = None;
    for (definition, destination, slots) in actions {
        if definition == other_sword {
            let last: i64 = sqlx::query_scalar(
                "SELECT max(placement_ordinal)::bigint FROM game_item_container_entries",
            )
            .fetch_one(pool)
            .await?;
            destination_ordinal = Some(last + 1);
        }
        let item = if destination == MainBackpack {
            inventory
                .equipment
                .iter()
                .find(|entry| entry.item.item_definition_ref == definition)
                .ok_or("equipped two-handed weapon")?
                .item
        } else {
            carried(&inventory, definition)?
        };
        inventory = exchange(
            client,
            generation,
            command,
            &ItemMoveIntent {
                source: item.handle,
                destination,
            },
        )
        .await?;
        command += 1;
        assert_eq!(
            inventory
                .equipment
                .iter()
                .map(|slot| (
                    slot.slot,
                    slot.item.item_definition_ref,
                    slot.item.count.get()
                ))
                .collect::<Vec<_>>(),
            slots
        );
        if definition == two_handed && destination == Equipment(RightHand) {
            refuse(
                client,
                (generation, command),
                carried(&inventory, shield)?.handle,
                Equipment(LeftHand),
                ItemMoveOutcome::SlotMismatch,
            )
            .await?;
            command += 1;
        }
    }
    assert_eq!(carried(&inventory, sword)?.count.get(), 1);
    assert!(
        inventory
            .entries
            .iter()
            .all(|item| item.item_definition_ref != ammo)
    );
    let rows: Vec<(Vec<u8>, i16, i64)> = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), s.slot, i.quantity FROM game_character_equipment_slots s
            JOIN game_item_instances i USING (item_instance_id) ORDER BY s.slot",
    ).fetch_all(pool).await?;
    assert_eq!(rows, [(id(75).to_vec(), 5, 1), (id(73).to_vec(), 10, 37)]);
    let returned: (Vec<u8>, i64) = sqlx::query_as(
        "SELECT uuid_send(parent_item_instance_id), placement_ordinal::bigint
            FROM game_item_container_entries WHERE item_instance_id = encode($1,'hex')::uuid",
    )
    .bind(id(74).as_slice())
    .fetch_one(pool)
    .await?;
    assert_eq!(
        returned,
        (
            id(70).to_vec(),
            destination_ordinal.ok_or("swap destination ordinal")?
        )
    );
    Ok(())
}

async fn stale_unequip(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    sword: std::num::NonZeroU32,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::UseCommand,
        equipment_move::move_equipment,
        item_move::{EquipmentMove, EquipmentMoveResult},
        item_view::ItemKey,
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let generation = admitted.continuity.connection_generation;
    let ordinal = admitted.continuity.next_command_id;
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        disconnected(end, "predecessor")
    };
    let driving = async {
        let inventory = read_inventory_snapshot(&mut client, generation).await?;
        let equipped = exchange(
            &mut client,
            generation,
            ordinal,
            &ItemMoveIntent {
                source: carried(&inventory, sword)?.handle,
                destination: ItemMoveDestination::Equipment(EquipmentSlot::RightHand),
            },
        )
        .await?;
        assert_eq!(equipped.equipment.len(), 1);
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (predecessor, ()) = tokio::try_join!(serving, driving)?;
    let actor = predecessor.runtime_actor.ok_or("predecessor actor")?;
    let successor = super::antidup::relogin(h, predecessor).await?;
    assert_ne!(successor, predecessor.game_session_id);
    let before = durable(&h.pool).await?;
    assert_eq!(before, (0, 1, 0, 1, 0));
    let result = move_equipment(
        owner,
        actor,
        UseCommand {
            game_session_id: predecessor.game_session_id,
            command_id: predecessor.continuity.next_command_id,
            item_fence: predecessor.item_fence,
        },
        EquipmentMove::Unequip {
            item: ItemKey::Instance(id(71)),
            from: EquipmentSlot::RightHand,
        },
    )
    .await;
    assert!(
        matches!(result, EquipmentMoveResult::Refused(_)),
        "old lease returned {result:?}"
    );
    assert_eq!(durable(&h.pool).await?, before);
    Ok(())
}

fn record_drag(name: String, bytes: &[u8]) -> TestResult {
    if RECORD_DRAG.try_with(|()| ()).is_ok()
        && let Some(directory) = std::env::var_os("F_ADD0012_CAPTURE_DIR")
    {
        std::fs::write(
            std::path::PathBuf::from(directory).join(format!("{name}.bin")),
            bytes,
        )?;
    }
    Ok(())
}
