#![allow(clippy::expect_used, clippy::panic)]
use super::*;
use crate::durability::item_transfer::ItemStackClass;
use oteryn_gameplay_items::item_transfer::CharacterBackpack;

struct Content;

impl ItemWeightLookup for Content {
    fn generation_digest(&self) -> [u8; 32] {
        [1; 32]
    }

    fn weight_of(
        &self,
        _definition: &TypedDefinitionRef,
    ) -> std::result::Result<u32, ItemWeightRefused> {
        Ok(1)
    }
}

impl ItemLoopContent for Content {
    fn loop_content_digest(&self) -> [u8; 32] {
        [1; 32]
    }

    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        let bag = matches!(definition.production_key.as_str(), "bag" | GOLD_POUCH);
        Some(ItemDefinitionFacts {
            weight: Some(1),
            definition: definition.clone(),
            stack: if bag {
                ItemStackClass::NonStackable
            } else {
                ItemStackClass::Stackable {
                    proven_maximum: None,
                }
            },
            container_capacity: bag.then_some(3),
            container_slot_equip_pattern: false,
        })
    }
}

fn id(last: u8) -> [u8; 16] {
    let mut id = [0; 16];
    id[0] = 1;
    id[6] = 0x70;
    id[8] = 0x80;
    id[15] = last;
    id
}

fn ids() -> MoveIds {
    MoveIds {
        transaction: id(200),
        event: id(201),
        fresh: id(202),
    }
}

fn item(last: u8, key: &str, quantity: u32) -> InventoryItem {
    InventoryItem {
        item_instance_id: id(last),
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "r".into(),
        },
        quantity,
    }
}

fn entry(last: u8, key: &str, quantity: u32, placement_ordinal: u64) -> BackpackEntry {
    BackpackEntry {
        item: item(last, key, quantity),
        placement_ordinal,
    }
}

/// Backpack 1: [bag 2 (9), arrows 3 x60 (5), runes 4 x10 (2)]; bag 2: [arrows 5 x70 (1)].
fn carried() -> ItemUseInventory {
    ItemUseInventory {
        content_revision: "c".into(),
        ruleset_revision: "r".into(),
        equipment: Vec::new(),
        backpack: Some(CharacterBackpack {
            backpack: item(1, "bag", 1),
            entries: vec![
                entry(2, "bag", 1, 9),
                entry(3, "arrow", 60, 5),
                entry(4, "rune", 10, 2),
            ],
            fluids: BTreeMap::new(),
        }),
        nested: vec![(id(2), entry(5, "arrow", 70, 1))],
        keys: Vec::new(),
        fluids: BTreeMap::new(),
        bound: Default::default(),
    }
}

fn into(item: u8, count: Option<u32>, container: u8) -> LoopMoveRequest {
    LoopMoveRequest {
        item: id(item),
        count,
        pickup_cell: None,
        destination: LoopDestination::Container(id(container)),
    }
}

fn plan(from: &ItemUseInventory, request: &LoopMoveRequest, slot: Option<u32>) -> CarriedMove {
    plan_carried_move(from, &Content, |_| true, (request, slot), ids())
}

fn planned(from: &ItemUseInventory, request: &LoopMoveRequest, slot: Option<u32>) -> PlannedMove {
    match plan(from, request, slot) {
        CarriedMove::Planned(planned) => *planned,
        other => panic!("not planned: {other:?}"),
    }
}

fn total(inventory: &ItemUseInventory) -> u32 {
    inventory
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .chain(inventory.nested.iter().map(|(_, entry)| entry))
        .map(|entry| entry.item.quantity)
        .sum()
}

#[test]
fn a_whole_stack_fills_the_newest_stack_and_moves_its_rest() {
    let before = carried();
    let moved = planned(&before, &into(3, None, 2), None);
    assert_eq!(
        moved.prepared.lines,
        vec![(id(5), 70, 100), (id(3), 60, 30)]
    );
    assert_eq!(moved.prepared.parent, Some(id(2)));
    assert_eq!(moved.prepared.fresh_id, None);
    assert_eq!(
        moved.after.nested,
        vec![
            (id(2), entry(3, "arrow", 30, 2)),
            (id(2), entry(5, "arrow", 100, 1)),
        ]
    );
    assert_eq!(total(&before), total(&moved.after));
    for touched in [1, 2, 3, 5] {
        assert!(moved.touches.contains(&id(touched)));
    }
}

#[test]
fn a_full_merge_retires_the_source() {
    let before = carried();
    let moved = planned(&before, &into(3, Some(30), 2), None);
    assert_eq!(
        moved.prepared.lines,
        vec![(id(5), 70, 100), (id(3), 60, 30)]
    );
    assert_eq!(moved.prepared.parent, None);
    let again = planned(&moved.after, &into(5, None, 2), None);
    assert_eq!(again.prepared.lines, vec![(id(5), 100, 100)]);

    let mut small = carried();
    small.nested = vec![(id(2), entry(5, "arrow", 7, 1))];
    let merged = planned(&small, &into(5, None, 1), None);
    assert_eq!(merged.prepared.lines, vec![(id(3), 60, 67), (id(5), 7, 0)]);
    assert!(merged.after.nested.is_empty());
    assert_eq!(total(&small), total(&merged.after));
}

#[test]
fn a_split_in_its_own_container_takes_the_given_id_and_no_sibling() {
    let mut before = carried();
    if let Some(bag) = before.backpack.as_mut() {
        bag.entries.remove(2);
    }
    let split = planned(&before, &into(3, Some(20), 1), None);
    assert_eq!(
        split.prepared.lines,
        vec![(id(3), 60, 40), (id(202), 0, 20)]
    );
    assert_eq!(split.prepared.fresh_id, Some(id(202)));
    assert_eq!(total(&before), total(&split.after));
}

#[test]
fn a_slot_keeps_the_ordinals_and_rotates_the_entries() {
    let before = carried();
    let sorted = planned(&before, &into(4, None, 1), Some(1));
    let entries = sorted.after.backpack.expect("backpack").entries;
    let order: Vec<_> = entries
        .iter()
        .map(|entry| (entry.item.item_instance_id, entry.placement_ordinal))
        .collect();
    assert_eq!(order, vec![(id(2), 10), (id(4), 9), (id(3), 5)]);
}

#[test]
fn refusals_are_those_of_the_transaction() {
    let before = carried();
    for (request, expected) in [
        (into(3, Some(0), 2), LoopMoveRefusal::Rejected),
        (into(3, Some(61), 2), LoopMoveRefusal::Rejected),
        (into(2, None, 2), LoopMoveRefusal::NotSupported),
        (into(2, None, 5), LoopMoveRefusal::NotSupported),
        (into(5, None, 4), LoopMoveRefusal::NotSupported),
        (into(4, Some(5), 1), LoopMoveRefusal::NoRoom),
    ] {
        assert!(
            matches!(plan(&before, &request, None), CarriedMove::Refused(refusal) if refusal == expected),
            "{request:?}"
        );
    }
}

#[test]
fn what_the_copy_does_not_hold_is_left_to_the_transaction() {
    let before = carried();
    let mut pickup = into(3, None, 2);
    pickup.pickup_cell = Some(vec![1]);
    for request in [pickup, into(77, None, 2), into(3, None, 77)] {
        assert!(matches!(
            plan(&before, &request, None),
            CarriedMove::NotFromMemory
        ));
    }
    // A swing takes its weapon and its ammunition from what is worn. No plan reaches the worn
    // quiver or what lies in it, so an unsaved move never leaves the stored ones behind.
    let mut armed = carried();
    armed.equipment.push(item(6, "bag", 1));
    for request in [into(3, None, 6), into(6, None, 2)] {
        assert!(matches!(
            plan(&armed, &request, None),
            CarriedMove::NotFromMemory
        ));
    }
    // A corpse in the backpack.
    assert!(matches!(
        plan_carried_move(
            &before,
            &Content,
            |_| false,
            (&into(3, None, 2), None),
            ids()
        ),
        CarriedMove::NotFromMemory
    ));
}

fn onto_the_ground(item: u8, count: Option<u32>) -> LoopMoveRequest {
    LoopMoveRequest {
        item: id(item),
        count,
        pickup_cell: None,
        destination: LoopDestination::Ground(LoopGround {
            spatial_position: vec![0; 10],
            map_revision: "m".into(),
            content_revision: "c".into(),
            placement_context: vec![1],
        }),
    }
}

#[test]
fn a_whole_stack_is_dropped_with_its_id() {
    let before = carried();
    let dropped = planned(&before, &onto_the_ground(5, None), None);
    assert_eq!(dropped.prepared.lines, vec![(id(5), 70, 70)]);
    assert_eq!(dropped.prepared.fresh_id, None);
    assert_eq!(dropped.prepared.parent, None);
    assert!(dropped.after.nested.is_empty());
    assert_eq!(dropped.dropped, Some(item(5, "arrow", 70)));
    assert_eq!(total(&before), total(&dropped.after) + 70);
    for touched in [1, 2, 5] {
        assert!(dropped.touches.contains(&id(touched)));
    }
}

#[test]
fn a_part_of_a_stack_is_dropped_with_the_given_id() {
    let before = carried();
    let dropped = planned(&before, &onto_the_ground(3, Some(20)), None);
    assert_eq!(
        dropped.prepared.lines,
        vec![(id(3), 60, 40), (id(202), 0, 20)]
    );
    assert_eq!(dropped.prepared.fresh_id, Some(id(202)));
    assert_eq!(dropped.dropped, Some(item(202, "arrow", 20)));
    assert_eq!(total(&before), total(&dropped.after) + 20);
    for (count, refusal) in [
        (0, LoopMoveRefusal::Rejected),
        (61, LoopMoveRefusal::Rejected),
    ] {
        assert!(matches!(
            plan(&before, &onto_the_ground(3, Some(count)), None),
            CarriedMove::Refused(found) if found == refusal
        ));
    }
}

/// What spills, opens, holds something or belongs to somebody for good. A slot is no place on
/// the Ground.
#[test]
fn a_drop_with_a_rule_of_its_own_is_left_to_the_transaction() {
    let mut before = carried();
    before.fluids.insert(id(4), 1);
    before.keys.push((id(5), 77));
    let left = |from: &ItemUseInventory, item, slot| {
        assert!(matches!(
            plan(from, &onto_the_ground(item, None), slot),
            CarriedMove::NotFromMemory
        ));
    };
    for item in [1, 2, 4, 5, 99] {
        left(&before, item, None);
    }
    left(&before, 3, Some(0));
    let mut bound = carried();
    bound.bound.insert(id(4));
    left(&bound, 4, None);
    // The part that is split off a bound stack may be bound as well.
    let split = planned(&bound, &into(4, Some(5), 2), None);
    left(&split.after, 202, None);
}
