//! Exact Rune source reservation on the same fenced transaction as caster payment.
//! The instance handle selects no authority: real nested custody/current revisions
//! and the active source-bound ItemCount rule are qualified by the Item owner.
#[cfg(test)]
use crate::durability::character_equipment::EquipmentSnapshot;
#[cfg(test)]
use crate::durability::spell_item_transaction as items;
#[cfg(test)]
use crate::durability::spell_items_abi::{DurableInventoryConsumption, InventoryCustody};
#[cfg(test)]
use oteryn_gameplay_durability::durability::native_world_items::QualifiedItemDefinition;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::rune_item_cast::{source_context};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::rune_item_cast::equipment_successor;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::rune_item_cast::{current_revision};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::rune_item_cast::reserve;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::durability::item_mint::{GroundPlacement, TypedDefinitionRef};
    fn source() -> DurableInventoryConsumption {
        DurableInventoryConsumption {
            item_instance_id: [7; 16],
            definition: QualifiedItemDefinition {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "source:rune".into(),
                    revision_ref: "r1".into(),
                },
                content_generation_digest: [4; 32],
                materializable: true,
                movable: true,
                stack_maximum: 100,
                container_capacity: None,
                inventory_destination: true,
                ground_destination: true,
                decay: None,
                decay_chain: Vec::new(),
                field_class: crate::durability::spell_items_abi::SpellFieldClass::NotField,
            },
            state_revision: 5,
            quantity_before: 2,
            quantity_after: 1,
            custody: InventoryCustody::Equipment {
                slot: 5,
                equipment_revision: 8,
            },
            caster_ground: GroundPlacement {
                spatial_position: vec![0; 10],
                corpse_ref: Vec::new(),
                map_revision: "map".into(),
                content_revision: "content".into(),
                native_room_placement_context: vec![3; 32],
            },
        }
    }
    fn equipment(source: &DurableInventoryConsumption) -> EquipmentSnapshot {
        EquipmentSnapshot {
            character: [1; 16],
            content_digest: [4; 32],
            character_revision: 7,
            revision: 8,
            combat_mode: None,
            items: vec![crate::durability::character_equipment::EquippedItem {
                wear: None,
                tier: 0,
                slot: 5,
                item_instance_id: source.item_instance_id,
                definition: source.definition.definition.clone(),
                quantity: source.quantity_before,
                state_revision: source.state_revision,
            }],
        }
    }
    #[test]
    fn exact_equipped_count_updates_source_once_and_exhaustion_removes_slot() {
        let mut source = source();
        let before = equipment(&source);
        let next = equipment_successor(&before, &source).unwrap();
        assert_eq!(next.revision, 9);
        assert_eq!(next.items[0].quantity, 1);
        assert_eq!(next.items[0].state_revision, 6);
        assert_eq!(before.revision, 8);
        assert_eq!(before.items[0].quantity, 2);
        source.quantity_before = 1;
        source.quantity_after = 0;
        let before = equipment(&source);
        assert!(
            equipment_successor(&before, &source)
                .unwrap()
                .items
                .is_empty()
        );
    }
    #[test]
    fn each_changed_predecessor_refuses_without_normalizing_inventory() {
        let source = source();
        let before = equipment(&source);
        for change in 0..6 {
            let mut changed = source.clone();
            match change {
                0 => changed.quantity_before += 1,
                1 => changed.quantity_after = 0,
                2 => changed.state_revision += 1,
                3 => changed.item_instance_id[0] += 1,
                4 => changed.definition.definition.revision_ref = "other".into(),
                _ => {
                    changed.custody = InventoryCustody::Equipment {
                        slot: 5,
                        equipment_revision: 9,
                    }
                }
            }
            assert!(
                equipment_successor(&before, &changed).is_err(),
                "mutation{change}"
            );
            assert_eq!(before, equipment(&source));
        }
    }
}
