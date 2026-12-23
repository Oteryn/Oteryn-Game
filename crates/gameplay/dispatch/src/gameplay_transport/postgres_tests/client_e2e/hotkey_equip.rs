// Wire tests: these cases send raw frames, not Session or a panel. The client path of this
// feature is covered by i17a (client path).
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case, count, count_for_item};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::{self as protocol, hotkey_equip as wire};

#[test]
fn wire_hotkey_equip() -> TestResult {
    support::scenario(Case::HotkeyEquip)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let key = "oteryn:item.tibia.i3264";
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, key, 1, 0)]).await?;
    let definition = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|index| index.definition_ref("Item", key, "definition-r1"))
        .ok_or("sword definition")?;
    // PlayLink::hotkey_equip_request -> hotkey_equip::command forwards these four
    // bytes. The session result codec is hotkey_equip::decode_reply.
    let payload = wire::Request { definition }.encode().to_vec();
    // The client resends the queued command's original ordinal on the same connection.
    let commands = [
        (1, wire::COMMAND_TYPE_HOTKEY_EQUIP, payload.clone()),
        (1, wire::COMMAND_TYPE_HOTKEY_EQUIP, payload),
    ];
    let frames = support::events(owner, *admitted, &commands).await?;
    let mut replies = 0;
    let mut statuses = Vec::new();
    let mut first_reply_payload = None;
    let mut equipped = false;
    for frame in &frames {
        let envelope = protocol::decode_wire_envelope(frame).map_err(debug)?;
        match envelope.message_type() {
            protocol::MessageType::CommandResult => {
                let result = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
                assert!(matches!(
                    result.status,
                    protocol::CommandStatus::Accepted | protocol::CommandStatus::DuplicateReplay
                ));
                statuses.push(result.status);
                assert_eq!(
                    wire::decode_reply(result.payload).map_err(debug)?,
                    protocol::item_view::ItemMoveOutcome::Moved
                );
                if let Some(first_reply_payload) = first_reply_payload {
                    assert_eq!(
                        result.payload, first_reply_payload,
                        "duplicate replay must return the original reply bytes"
                    );
                } else {
                    first_reply_payload = Some(result.payload);
                }
                replies += 1;
            }
            protocol::MessageType::StateDelta => {
                let delta = protocol::decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == protocol::item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                    let inventory =
                        protocol::item_view::decode_character_inventory_with_equip_drop(
                            delta.payload,
                            true,
                        )
                        .map_err(debug)?;
                    equipped |= inventory
                        .equipment
                        .iter()
                        .any(|entry| entry.item.item_definition_ref == definition);
                }
            }
            _ => {}
        }
    }
    assert_eq!(replies, 2);
    assert_eq!(
        statuses,
        [
            protocol::CommandStatus::Accepted,
            protocol::CommandStatus::DuplicateReplay
        ]
    );
    assert!(equipped, "client inventory event equips the sword");
    assert_eq!(
        count(h, "SELECT count(*) FROM game_character_equipment_slots").await?,
        1
    );
    assert_eq!(count(h,"SELECT count(*) FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i3264'").await?,0);
    assert_eq!(
        count(h, "SELECT count(*) FROM game_character_equipment_receipts").await?,
        1
    );
    Ok(())
}

#[test]
fn hotkey_equips_leather_helmet_to_head_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    support::scenario_with_admin(Case::HotkeyEquipLeatherHelmet, admin)
}

pub(super) async fn exercise_leather_helmet(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use protocol::item_view::{self, EquipmentSlot, ItemMoveOutcome};

    let key = "oteryn:item.tibia.i3355";
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, key, 1, 0)]).await?;
    let definition = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|index| index.definition_ref("Item", key, "definition-r1"))
        .ok_or("leather helmet definition")?;
    let payload = wire::Request { definition }.encode().to_vec();
    let frames = support::events(
        owner,
        admitted,
        &[(1, wire::COMMAND_TYPE_HOTKEY_EQUIP, payload)],
    )
    .await?;
    let mut moved = false;
    let mut equipped_on_head = false;
    for frame in frames {
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            protocol::MessageType::CommandResult => {
                let result = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.status, protocol::CommandStatus::Accepted);
                assert_eq!(
                    wire::decode_reply(result.payload).map_err(debug)?,
                    ItemMoveOutcome::Moved
                );
                moved = true;
            }
            protocol::MessageType::StateDelta => {
                let delta = protocol::decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                    let inventory = item_view::decode_character_inventory_with_equip_drop(
                        delta.payload,
                        true,
                    )
                    .map_err(debug)?;
                    equipped_on_head |= inventory.equipment.iter().any(|entry| {
                        entry.slot == EquipmentSlot::Head
                            && entry.item.item_definition_ref == definition
                    });
                }
            }
            _ => {}
        }
    }
    assert!(moved, "hotkey returned Moved");
    assert!(
        equipped_on_head,
        "inventory delta equips the leather helmet on HEAD"
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM game_character_equipment_slots").await?,
        1
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM game_character_equipment_receipts").await?,
        1
    );
    // Storage slot 1 is head; operation 1 is a movement.
    assert_eq!(count_for_item(h, "SELECT count(*) FROM game_character_equipment_slots s JOIN game_character_equipment_receipts r ON r.transaction_id=s.placed_transaction_id AND r.item_instance_id=s.item_instance_id AND r.to_slot=s.slot AND r.operation=1 AND r.command_id=1 WHERE s.item_instance_id=encode($1,'hex')::uuid AND s.slot=1", 90).await?, 1);
    assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 0);
    eprintln!("POSTGRES_CASE_COMPLETED hotkey_equips_leather_helmet_to_head");
    Ok(())
}

#[test]
fn open_pvp_knight_hotkey_equips_and_publishes_tier_zero_axe_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    support::scenario_with_admin(Case::HotkeyEquipOpenPvp, admin)
}

pub(super) async fn exercise_open_pvp(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    use protocol::item_view::{self, ItemMoveOutcome};

    let axe = "oteryn:item.tibia.i3276";
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native gameplay")?;
    let definition = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", axe, "definition-r1"))
        .ok_or("axe definition")?;
    let formula = native.training_formula().ok_or("training formula")?;
    let before = DurableBuildState::default();
    let knight = convert_vocation(formula, &before, "knight").map_err(debug)?;
    owner
        .root
        .commit_character_build(
            owner.character,
            owner.holder,
            super::super::death_ml_loss_composed_fixtures::current_fence(
                owner,
                admitted.game_session_id,
            )
            .await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(89)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before,
                after: knight,
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'pvp-live-fixture')")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    let shield = "oteryn:item.tibia.i3425";
    let shield_ref = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", shield, "definition-r1"))
        .ok_or("starter shield definition")?;
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, axe, 1, 0), (91, shield, 1, 0)])
        .await?;
    // Model the already-worn starter shield so the axe must preserve its occupancy.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("WITH shield AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING character_id,world_id,item_instance_id,placed_transaction_id) INSERT INTO game_character_equipment_slots(character_id,world_id,item_instance_id,placed_transaction_id,slot) SELECT character_id,world_id,item_instance_id,placed_transaction_id,6 FROM shield")
        .bind(id(91).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    let payload = wire::TieredRequest {
        request: wire::Request { definition },
        upgrade_tier: Some(0),
    }
    .encode()
    .ok_or("tier-zero axe payload")?;
    let frames = support::events(
        owner,
        admitted,
        &[
            (1, wire::COMMAND_TYPE_HOTKEY_EQUIP, payload),
            (2, wire::COMMAND_TYPE_HOTKEY_EQUIP, Vec::new()),
        ],
    )
    .await?;
    let mut moved = false;
    let mut rejected = false;
    let mut published = false;
    for frame in frames {
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            protocol::MessageType::CommandResult => {
                let result = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
                if result.command_id == 2 {
                    assert_eq!(result.status, protocol::CommandStatus::Accepted);
                    assert_eq!(
                        wire::decode_reply(result.payload).map_err(debug)?,
                        ItemMoveOutcome::Rejected
                    );
                    rejected = true;
                    continue;
                }
                assert_eq!(result.command_id, 1);
                assert_eq!(result.status, protocol::CommandStatus::Accepted);
                assert_eq!(
                    wire::decode_reply(result.payload).map_err(debug)?,
                    ItemMoveOutcome::Moved
                );
                moved = true;
            }
            protocol::MessageType::StateDelta => {
                let delta = protocol::decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                    let inventory =
                        item_view::decode_character_inventory_with_equip_drop(delta.payload, true)
                            .map_err(debug)?;
                    published |= inventory
                        .equipment
                        .iter()
                        .any(|entry| entry.item.item_definition_ref == definition)
                        && inventory
                            .equipment
                            .iter()
                            .any(|entry| entry.item.item_definition_ref == shield_ref)
                        && inventory
                            .entries
                            .iter()
                            .all(|entry| entry.item_definition_ref != definition);
                }
            }
            _ => {}
        }
    }
    assert!(moved, "command 348 returned Moved");
    assert!(rejected, "malformed hotkey returned a typed rejection");
    assert!(
        published,
        "the inventory delta transferred the axe to equipment"
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM game_character_equipment_slots").await?,
        2
    );
    // Only the axe moved through the server; the seeded shield has no receipt.
    assert_eq!(
        count(h, "SELECT count(*) FROM game_character_equipment_receipts").await?,
        1
    );
    // Storage slot 5 is the weapon hand and slot 6 the shield hand.
    assert_eq!(count_for_item(h, "SELECT count(*) FROM game_character_equipment_slots s JOIN game_character_equipment_receipts r ON r.transaction_id=s.placed_transaction_id AND r.item_instance_id=s.item_instance_id AND r.to_slot=s.slot AND r.operation=1 AND r.command_id=1 WHERE s.item_instance_id=encode($1,'hex')::uuid AND s.slot=5", 90).await?, 1);
    assert_eq!(count_for_item(h, "SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid AND slot=6", 91).await?, 1);
    assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 0);
    Ok(())
}
