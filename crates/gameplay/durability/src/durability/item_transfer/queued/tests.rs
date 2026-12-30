#![allow(clippy::expect_used, clippy::panic)]
use super::*;
use crate::foundation::CommandId;
use std::collections::BTreeMap;

/// Everything weighs one unit.
struct Content;

impl ItemWeightLookup for Content {
    fn generation_digest(&self) -> [u8; 32] {
        [1; 32]
    }

    fn wheel_premium_current(&self, _account: [u8; 16]) -> bool {
        true
    }

    fn weight_of(
        &self,
        _definition: &TypedDefinitionRef,
    ) -> std::result::Result<u32, ItemWeightRefused> {
        Ok(1)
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

fn character(last: u8) -> CharacterId {
    CharacterId::from_bytes(id(last)).expect("a Character")
}

fn definition(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "r".into(),
    }
}

/// Loot that the server changes by itself after its pickup.
const KEPT_BY_THE_SERVER: [&str; 2] = [
    first_move_decay::MIMAR_CRYSTAL_KEY,
    crate::durability::world_event::bank_robbery::BAG,
];

fn facts(key: &str) -> ItemDefinitionFacts {
    let bag = key == "bag";
    ItemDefinitionFacts {
        weight: Some(1),
        definition: definition(key),
        stack: if matches!(key, "bag" | "sword") || KEPT_BY_THE_SERVER.contains(&key) {
            ItemStackClass::NonStackable
        } else {
            ItemStackClass::Stackable {
                proven_maximum: None,
            }
        },
        container_capacity: bag.then_some(3),
        container_slot_equip_pattern: bag,
    }
}

fn entry(last: u8, key: &str, quantity: u32, placement_ordinal: u64) -> BackpackEntry {
    BackpackEntry {
        item: InventoryItem {
            item_instance_id: id(last),
            definition: definition(key),
            quantity,
        },
        placement_ordinal,
    }
}

/// Backpack 1 with room for three: [arrows 2 x60 (5)].
fn carried() -> ItemUseInventory {
    ItemUseInventory {
        content_revision: "c".into(),
        ruleset_revision: "r".into(),
        equipment: Vec::new(),
        backpack: Some(CharacterBackpack {
            backpack: entry(1, "bag", 1, 0).item,
            entries: vec![entry(2, "arrow", 60, 5)],
            fluids: BTreeMap::new(),
        }),
        nested: Vec::new(),
        keys: Vec::new(),
        fluids: BTreeMap::new(),
        bound: Default::default(),
        timed: Default::default(),
        torches: Default::default(),
    }
}

/// Corpse 10 of the owner 100.
fn corpse() -> CorpseCopy {
    CorpseCopy::for_test(
        id(10),
        id(100),
        vec![
            entry(11, "sword", 1, 1),
            entry(12, "arrow", 40, 2),
            entry(13, "arrow", 70, 3),
        ],
    )
}

fn request(item: u8, key: &str) -> ItemTransferRequest {
    ItemTransferRequest {
        weight_generation_digest: [1; 32],
        command: CommandRef::new(
            GameSessionId::decode(&id(150)).expect("a session"),
            CommandId::new(1).expect("a command"),
        ),
        source_item_instance_id: id(item),
        destination: ItemTransferDestination::MainBackpack,
        item: facts(key),
        backpack: Some(facts("bag")),
        content_revision: "c".into(),
        ruleset_revision: "r".into(),
        sim_revision: "s".into(),
    }
}

fn facts_of(looter: u8, free: bool, limit: u64) -> LootFacts {
    LootFacts {
        character: character(looter),
        free,
        limit,
    }
}

fn loot(corpse: &CorpseCopy, item: u8, key: &str, facts: LootFacts) -> CorpseLoot {
    plan_corpse_loot(
        (&carried(), corpse),
        request(item, key),
        facts,
        &Content,
        LootIds {
            transaction: id(200),
            event: id(201),
        },
    )
}

fn planned(item: u8, key: &str) -> PlannedLoot {
    match loot(&corpse(), item, key, facts_of(100, false, 1_000)) {
        CorpseLoot::Planned(planned) => *planned,
        CorpseLoot::NotFromMemory => panic!("this loot is known"),
    }
}

fn entries(inventory: &ItemUseInventory) -> Vec<(u8, u32, u64)> {
    let backpack = inventory.backpack.as_ref().expect("a backpack");
    backpack
        .entries
        .iter()
        .map(|entry| {
            (
                entry.item.item_instance_id[15],
                entry.item.quantity,
                entry.placement_ordinal,
            )
        })
        .collect()
}

fn left(corpse: &CorpseCopy) -> Vec<u8> {
    corpse
        .entries
        .iter()
        .map(|entry| entry.item.item_instance_id[15])
        .collect()
}

#[test]
fn loot_becomes_the_newest_entry() {
    let planned = planned(11, "sword");
    assert_eq!(entries(&planned.after), [(11, 1, 6), (2, 60, 5)]);
    assert_eq!(left(&planned.corpse), [12, 13]);
    assert_eq!(planned.touches(), [id(11), id(10), id(1)]);
}

#[test]
fn a_stack_that_fits_is_merged() {
    let planned = planned(12, "arrow");
    assert_eq!(entries(&planned.after), [(2, 100, 5)]);
    assert_eq!(left(&planned.corpse), [11, 13]);
    assert_eq!(planned.touches(), [id(12), id(10), id(2), id(1)]);
}

#[test]
fn a_bound_stack_takes_no_loot() {
    let mut carried = carried();
    carried.bound.insert(id(2));
    let planned = plan_corpse_loot(
        (&carried, &corpse()),
        request(12, "arrow"),
        facts_of(100, false, 1_000),
        &Content,
        LootIds {
            transaction: id(200),
            event: id(201),
        },
    );
    assert!(matches!(
        planned,
        CorpseLoot::Planned(planned) if entries(&planned.after) == [(12, 40, 6), (2, 60, 5)]
    ));
}

#[test]
fn a_stack_that_does_not_fit_keeps_its_rest() {
    let planned = planned(13, "arrow");
    assert_eq!(entries(&planned.after), [(13, 30, 6), (2, 100, 5)]);
    assert_eq!(left(&planned.corpse), [11, 12]);
}

#[test]
fn a_receipt_proves_only_the_result_that_was_shown() {
    let planned = planned(13, "arrow");
    let TransferPlan::TopUp {
        receiver, position, ..
    } = planned.effect.plan
    else {
        panic!("the stack is topped up");
    };
    let mut receipt = CommittedItemTransfer {
        transaction_id: id(200),
        event_id: id(201),
        occurred_at_unix_ms: 1,
        envelope_sha256: [0; 32],
        shape: TransferShape::TopUp,
        source_item_instance_id: id(13),
        source_quantity_before: 70,
        source_quantity_after: 30,
        receiver: Some(receiver),
        destination: Some(position),
    };
    assert!(planned.effect.is_receipt(&receipt));
    receipt.source_quantity_after = 29;
    assert!(!planned.effect.is_receipt(&receipt));
}

#[test]
fn others_wait_until_the_window_is_over() {
    let of = |looter, free| loot(&corpse(), 11, "sword", facts_of(looter, free, 1_000));
    assert!(matches!(of(101, false), CorpseLoot::NotFromMemory));
    assert!(matches!(of(101, true), CorpseLoot::Planned(_)));
    assert!(matches!(of(100, false), CorpseLoot::Planned(_)));
}

#[test]
fn a_looted_item_is_gone_for_the_next_player() {
    let after = planned(11, "sword").corpse;
    let next = loot(&after, 11, "sword", facts_of(101, true, 1_000));
    assert!(matches!(next, CorpseLoot::NotFromMemory));
}

#[test]
fn weight_beyond_the_limit_is_left_to_the_transaction() {
    // One backpack, 60 arrows and the sword.
    let of = |limit| loot(&corpse(), 11, "sword", facts_of(100, false, limit));
    assert!(matches!(of(62), CorpseLoot::Planned(_)));
    assert!(matches!(of(61), CorpseLoot::NotFromMemory));
}

#[test]
fn what_the_copies_do_not_know_is_left_to_the_transaction() {
    let mut special = corpse();
    special.special.push(id(11));
    let facts = facts_of(100, false, 1_000);
    let of = |corpse: &CorpseCopy, key: &str| loot(corpse, 11, key, facts);
    assert!(matches!(of(&special, "sword"), CorpseLoot::NotFromMemory));

    for key in KEPT_BY_THE_SERVER {
        let mut kept = corpse();
        kept.entries[0].item.definition = definition(key);
        assert!(matches!(of(&kept, key), CorpseLoot::NotFromMemory), "{key}");
    }
}

#[test]
fn a_full_backpack_is_left_to_the_transaction() {
    let mut full = carried();
    let backpack = full.backpack.as_mut().expect("a backpack");
    backpack.entries = vec![
        entry(3, "sword", 1, 9),
        entry(4, "sword", 1, 8),
        entry(5, "sword", 1, 7),
    ];
    let planned = plan_corpse_loot(
        (&full, &corpse()),
        request(11, "sword"),
        facts_of(100, false, 1_000),
        &Content,
        LootIds {
            transaction: id(200),
            event: id(201),
        },
    );
    assert!(matches!(planned, CorpseLoot::NotFromMemory));
}

#[test]
fn hidden_weight_lowers_the_limit() {
    // The copy weighs 61. The database says 81, so a quiver and a pouch hold 20 more.
    assert_eq!(carried_limit(&carried(), (400, 81), &Content), Some(380));
    assert_eq!(carried_limit(&carried(), (400, 60), &Content), None);
    assert_eq!(carried_limit(&carried(), (10, 81), &Content), None);
}

#[test]
fn bonuses_that_can_end_do_not_count() {
    assert!(!LastingCapacity(&Content).wheel_premium_current([0; 16]));
    assert!(LastingCapacity(&Content).imbuement_suspended("any"));
}

#[test]
fn only_a_full_merge_fits_a_tree_of_500_items() {
    let of = |nested: usize, item: u8, key: &str| {
        let mut full = carried();
        full.nested = vec![(id(2), entry(9, "sword", 1, 1)); nested];
        plan_corpse_loot(
            (&full, &corpse()),
            request(item, key),
            facts_of(100, false, 1_000),
            &Content,
            LootIds {
                transaction: id(200),
                event: id(201),
            },
        )
    };
    assert!(matches!(of(498, 11, "sword"), CorpseLoot::Planned(_)));
    assert!(matches!(of(499, 11, "sword"), CorpseLoot::NotFromMemory));
    assert!(matches!(of(499, 13, "arrow"), CorpseLoot::NotFromMemory));
    assert!(matches!(of(499, 12, "arrow"), CorpseLoot::Planned(_)));
}
