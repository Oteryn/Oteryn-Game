//! Hotkey Equip over the real node; reference: `client_e2e/hotkey_equip.rs`.
use super::*;
use oteryn_protocol_oteryn::item_view as items;
pub(super) async fn hotkey_equip(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<()> {
    use oteryn_dev_client::{client_runtime, client_ui};
    use oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_HOTKEY_EQUIP_V1)
    {
        // Only bundle Worlds offer this owner; native_for_move needs pinned Item content.
        evidence("mechanic=hotkey_equip skipped=entry_room_has_no_native_equipment_content");
        return Ok(());
    }
    // The mechanic declares its own item: a hand or armour piece the character already wears goes
    // to the backpack first, so the shortcut has a known item and a known slot to return it to.
    let (definition, slot) = carry_worn_item(client).await?;
    let mut panel = client_ui::hotkey_equip::HotkeyEquipPanel {
        selected: true,
        tiered: client.selected_capabilities().contains(
            &oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1,
        ),
        item_definition: definition,
        ..Default::default()
    };
    let command =
        client_ui::hotkey_equip::control_request(&mut panel).ok_or("hotkey equip request")?;
    let response = client_runtime::raw_feature::send(
        client.session_mut(),
        &client_runtime::raw_feature::FeatureCommand {
            capability: command.capability,
            kind: command.command_type,
            payload: command.payload,
        },
    )
    .await?;
    client_ui::hotkey_equip::apply_result(&mut panel, &response);
    if panel.outcome != Some(items::ItemMoveOutcome::Moved) {
        return Err(format!(
            "hotkey equip did not move equipment: {:?} status={:?} feedback={:?}",
            panel.outcome, response.status, panel.feedback
        )
        .into());
    }
    settle(client, "equip", |inventory| {
        worn_in(inventory, slot) == Some(definition) && carried(inventory, definition) == 0
    })
    .await?;
    evidence(&format!(
        "mechanic=hotkey_equip state=equipped definition={definition} slot={slot:?}"
    ));
    Ok(())
}

/// Moves one worn, hotkey-equippable single item to the main backpack and returns its definition
/// and the slot it left. The carry must hold no other item of that definition.
async fn carry_worn_item(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<(u32, items::EquipmentSlot)> {
    let inventory = client.inventory().ok_or("hotkey equip inventory absent")?;
    let mut chosen = None;
    for equipped in &inventory.equipment {
        let definition = equipped.item.item_definition_ref.get();
        if equipped.item.count.get() == 1
            && carried(inventory, definition) == 0
            && pinned_equipment_class(definition)? == EquipmentClass::Equippable
        {
            chosen = Some((definition, equipped.slot, equipped.item.handle));
            break;
        }
    }
    let (definition, slot, handle) = chosen.ok_or_else(|| {
        format!(
            "hotkey equip needs a worn equippable item; worn={:?}",
            inventory.equipment
        )
    })?;
    let moved = client
        .move_item(&items::ItemMoveIntent {
            source: handle,
            destination: items::ItemMoveDestination::MainBackpack,
        })
        .await?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("hotkey equip could not carry its item: {moved:?}").into());
    }
    settle(client, "unequip", |inventory| {
        worn_in(inventory, slot).is_none() && carried(inventory, definition) == 1
    })
    .await?;
    Ok((definition, slot))
}

fn worn_in(
    inventory: &oteryn_dev_client::CharacterInventory,
    slot: items::EquipmentSlot,
) -> Option<u32> {
    inventory
        .equipment
        .iter()
        .find(|equipped| equipped.slot == slot)
        .map(|equipped| equipped.item.item_definition_ref.get())
}

fn carried(inventory: &oteryn_dev_client::CharacterInventory, definition: u32) -> usize {
    inventory
        .entries
        .iter()
        .filter(|item| item.item_definition_ref.get() == definition)
        .count()
}

async fn settle(
    client: &mut oteryn_dev_client::DevClientSession,
    step: &str,
    ready: impl Fn(&oteryn_dev_client::CharacterInventory) -> bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !client.inventory().is_some_and(&ready) {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "hotkey equip {step} inventory delta missing: {:?}",
                client.inventory()
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EquipmentClass {
    /// A pattern names one of the eight hotkey slots (not Container or Extra).
    Equippable,
    /// Content says the item has no equipment pattern in those slots.
    NotEquipment,
    /// Unknown or conflicting content: proves nothing either way.
    Unproven,
}

/// The pinned item profile's equipment semantics for a carried definition.
fn pinned_equipment_class(definition: u32) -> TestResult<EquipmentClass> {
    use crate::content::ReferenceEquipmentSlot as Slot;
    use crate::content::ReferenceItemField::{Known, NotApplicable};
    let input = crate::qualification::client_world::native_input()?;
    let index = crate::content::item_ref::ItemDefinitionIndex::decode(
        &input
            .item_keys
            .as_ref()
            .ok_or("qualification Item keys missing")?
            .bytes,
    )?;
    let profiles: crate::content::native_gameplay::ItemProfilesDocument = serde_json::from_slice(
        &input
            .item_profiles
            .as_ref()
            .ok_or("pinned item profiles absent")?
            .bytes,
    )?;
    let record = profiles
        .records
        .iter()
        .find(|record| {
            let key = &record.production_definition.production_key;
            index
                .revision(key)
                .and_then(|revision| index.definition_ref("Item", key, revision))
                .is_some_and(|reference| reference.get() == definition)
        })
        .ok_or_else(|| {
            format!("hotkey equip definition {definition} absent from pinned item profiles")
        })?;
    Ok(match &record.semantics.equipment {
        NotApplicable => EquipmentClass::NotEquipment,
        Known(equipment) => match &equipment.patterns {
            NotApplicable => EquipmentClass::NotEquipment,
            Known(patterns) => {
                if patterns.iter().any(|pattern| {
                    !matches!(pattern.primary_slot, Known(Slot::Container | Slot::Extra))
                }) {
                    EquipmentClass::Equippable
                } else {
                    EquipmentClass::NotEquipment
                }
            }
            _ => EquipmentClass::Unproven,
        },
        _ => EquipmentClass::Unproven,
    })
}

#[test]
fn pinned_profiles_classify_the_sword_as_equipment_and_the_rope_as_not() -> TestResult<()> {
    let input = crate::qualification::client_world::native_input()?;
    let index = crate::content::item_ref::ItemDefinitionIndex::decode(
        &input
            .item_keys
            .as_ref()
            .ok_or("qualification Item keys missing")?
            .bytes,
    )?;
    let reference = |key: &str| -> TestResult<u32> {
        let revision = index.revision(key).ok_or("Item absent")?;
        Ok(index
            .definition_ref("Item", key, revision)
            .ok_or("Item ref missing")?
            .get())
    };
    assert_eq!(
        pinned_equipment_class(reference("oteryn:item.tibia.i3264")?)?,
        EquipmentClass::Equippable
    );
    assert_eq!(
        pinned_equipment_class(reference("oteryn:item.tibia.i3003")?)?,
        EquipmentClass::NotEquipment
    );
    Ok(())
}
