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
        timed: Default::default(),
        torches: Default::default(),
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

/// The database refuses a plain move of an item on which a clock runs. Shown from memory, it would
/// take the unsaved play before it along.
#[test]
fn an_item_with_a_running_clock_is_left_to_its_transaction() {
    let mut inventory = carried();
    inventory.timed.insert(id(4));
    let left = |inventory: &ItemUseInventory, request: &LoopMoveRequest| {
        matches!(plan(inventory, request, None), CarriedMove::NotFromMemory)
    };
    assert!(left(&inventory, &into(4, None, 2)));
    assert!(left(&inventory, &into(4, Some(5), 2)));
    assert!(left(&inventory, &onto_the_ground(4, None)));
    // The rest of the bag still moves, but not into a stack whose clock runs.
    planned(&inventory, &into(3, None, 2), None);
    inventory.timed.insert(id(5));
    assert!(left(&inventory, &into(3, None, 2)));
}

/// `item` as another player just left it on the cell of [`onto_the_ground`].
#[test]
fn an_item_that_can_break_is_left_to_its_transaction() {
    for key in ["oteryn:item.tibia.i227", "oteryn:item.tibia.i21208"] {
        let mut inventory = carried();
        let backpack = inventory.backpack.as_mut().expect("backpack");
        let entry = backpack
            .entries
            .iter_mut()
            .find(|entry| entry.item.item_instance_id == id(4))
            .expect("item");
        entry.item.quantity = 1;
        entry.item.definition.production_key = key.into();
        entry.item.definition.revision_ref = "definition-r1".into();
        for request in [into(4, None, 2), onto_the_ground(4, None)] {
            assert!(
                matches!(plan(&inventory, &request, None), CarriedMove::NotFromMemory),
                "{key}"
            );
        }
    }
}

fn lying(item: InventoryItem) -> Arc<LoopGroundItem> {
    let world = crate::foundation::WorldId::decode(&id(240)).expect("world");
    let scope = crate::foundation::RuntimeScopeRefV1::channel(
        world,
        crate::foundation::ChannelId::decode(&id(241)).expect("channel"),
    );
    Arc::new(LoopGroundItem {
        native_corpse: false,
        player_corpse: false,
        source_native_ground: false,
        source_plain_corpse: false,
        field_collision: None,
        stack_ordinal: u64::MAX,
        item: GroundItemInstance {
            item_instance_id: item.item_instance_id,
            world_id: world,
            runtime_scope: scope,
            definition: item.definition,
            quantity: item.quantity,
            runtime_scope_ownership_generation: 1,
            ground: GroundPlacement {
                spatial_position: vec![0; 10],
                corpse_ref: Vec::new(),
                map_revision: "m".into(),
                content_revision: "c".into(),
                native_room_placement_context: vec![1],
            },
            minted_transaction_id: id(9),
        },
    })
}

fn pick_up(
    from: &ItemUseInventory,
    limit: u64,
    item: InventoryItem,
    change: impl FnOnce(&mut LoopMoveRequest),
) -> CarriedMove {
    let mut request = into(item.item_instance_id[15], None, 2);
    request.pickup_cell = Some(vec![0; 10]);
    change(&mut request);
    plan_dropped_pickup(
        (from, limit),
        &lying(item),
        &Content,
        |_| true,
        (&request, None),
        ids(),
    )
}

#[test]
fn an_unsaved_drop_is_picked_up_whole() {
    let before = carried();
    let CarriedMove::Planned(taken) = pick_up(&before, 1_000, item(30, "rune", 7), |_| {}) else {
        panic!("a plain stack");
    };
    assert_eq!(taken.prepared.lines, vec![(id(30), 7, 7)]);
    assert_eq!(taken.prepared.parent, Some(id(2)));
    assert!(taken.lifted.is_some() && taken.dropped.is_none());
    assert_eq!(total(&before) + 7, total(&taken.after));
    for touched in [1, 2, 30] {
        assert!(taken.touches.contains(&id(touched)));
    }

    // It fills the stack that is there, and the rest gets a place of its own.
    let CarriedMove::Planned(merged) = pick_up(&before, 1_000, item(30, "arrow", 50), |_| {})
    else {
        panic!("a plain stack");
    };
    assert_eq!(
        merged.prepared.lines,
        vec![(id(5), 70, 100), (id(30), 50, 20)]
    );
    assert_eq!(total(&before) + 50, total(&merged.after));
}

/// The weight is exact, and what is not plainly fine is said by the transaction.
#[test]
fn a_pickup_with_a_doubt_is_left_to_the_transaction() {
    let before = carried();
    let weighs = crate::durability::item_transfer::queued::carried_weight(&before, &Content)
        .expect("every weight is known");
    let rune = || item(30, "rune", 7);
    assert!(matches!(
        pick_up(&before, weighs + 7, rune(), |_| {}),
        CarriedMove::Planned(_)
    ));
    let left = |limit, item, change: fn(&mut LoopMoveRequest)| {
        assert!(matches!(
            pick_up(&before, limit, item, change),
            CarriedMove::NotFromMemory
        ));
    };
    left(weighs + 6, rune(), |_| {});
    left(1_000, rune(), |request| request.count = Some(3));
    left(1_000, rune(), |request| request.pickup_cell = None);
    left(1_000, rune(), |request| {
        request.pickup_cell = Some(vec![1; 10]);
    });
    left(1_000, rune(), |request| request.item = id(31));
    left(1_000, rune(), |request| {
        request.destination = onto_the_ground(30, None).destination;
    });
    // The main backpack has its three entries.
    left(1_000, item(30, "stone", 7), |request| {
        request.destination = LoopDestination::MainBackpack;
    });
    left(
        1_000,
        item(30, first_move_decay::MIMAR_CRYSTAL_KEY, 1),
        |_| {},
    );
    // It is carried already: the copy and the Ground cannot both be right.
    left(1_000, item(5, "arrow", 70), |_| {});
}

#[test]
fn only_stacks_with_the_same_binding_merge() {
    let request = into(3, None, 2);
    let lines = |inventory: &ItemUseInventory| match plan(inventory, &request, None) {
        CarriedMove::Planned(planned) => planned.prepared.lines,
        _ => Vec::new(),
    };
    let mut inventory = carried();
    assert_eq!(
        lines(&inventory),
        [(id(5), 70, 100), (id(3), 60, 30)],
        "nobody is bound"
    );
    inventory.bound.insert(id(5));
    assert_eq!(lines(&inventory), [(id(3), 60, 60)]);
    inventory.bound.insert(id(3));
    assert!(matches!(
        plan(&inventory, &request, None),
        CarriedMove::NotFromMemory
    ));
    inventory.bound.remove(&id(5));
    assert_eq!(lines(&inventory), [(id(3), 60, 60)]);
}
