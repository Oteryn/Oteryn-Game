#![allow(clippy::expect_used, clippy::panic)]
use super::*;
use crate::durability::item_transfer::{ItemStackClass, ItemWeightLookup, ItemWeightRefused};
use crate::foundation::{CommandId, GameSessionId};
use oteryn_gameplay_items::item_transfer::CharacterBackpack;
use oteryn_gameplay_items::quick_loot::LootCategory;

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

fn entry(last: u8, key: &str, quantity: u32, placement_ordinal: u64) -> BackpackEntry {
    BackpackEntry {
        item: InventoryItem {
            item_instance_id: id(last),
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: "r".into(),
            },
            quantity,
        },
        placement_ordinal,
    }
}

/// Backpack 1: [`sack` 2 (2), arrows 3 x60 (1)]. The sack is empty.
fn carried(sack: &str) -> ItemUseInventory {
    ItemUseInventory {
        content_revision: "c".into(),
        ruleset_revision: "r".into(),
        equipment: Vec::new(),
        backpack: Some(CharacterBackpack {
            backpack: entry(1, "bag", 1, 0).item,
            entries: vec![entry(2, sack, 1, 2), entry(3, "arrow", 60, 1)],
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

const LOOTER: u8 = 40;

fn corpse(last: u8, entries: Vec<BackpackEntry>) -> (Arc<CorpseCopy>, bool) {
    let copy = CorpseCopy::for_test(id(last), id(LOOTER), entries);
    (Arc::new(copy), true)
}

/// Corpse 50: [arrows 51 x30, a rune 52]; corpse 60: [arrows 61 x70].
fn corpses() -> Vec<(Arc<CorpseCopy>, bool)> {
    vec![
        corpse(50, vec![entry(51, "arrow", 30, 1), entry(52, "rune", 1, 2)]),
        corpse(60, vec![entry(61, "arrow", 70, 1)]),
    ]
}

/// Corpse 50 with a rune, for which every backpack here has room.
fn rune() -> Vec<(Arc<CorpseCopy>, bool)> {
    vec![corpse(50, vec![entry(51, "rune", 1, 1)])]
}

fn plan_with(
    carried: &ItemUseInventory,
    settings: &DurableQuickLootSettings,
    limit: u64,
    corpses: &[(Arc<CorpseCopy>, bool)],
    selected: Option<[u8; 16]>,
) -> Option<PlannedQuickLoot> {
    let ask = QuickLootAsk {
        command: CommandRef::new(
            GameSessionId::decode(&id(45)).expect("session"),
            CommandId::new(7).expect("command"),
        ),
        command_type: wire::COMMAND_TYPE_QUICK_LOOT,
        payload: vec![1],
        action: if selected.is_some() {
            QuickLootAction::Click
        } else {
            QuickLootAction::LootAll
        },
        selected,
        cell: [0; 10],
        loop_map_revision: None,
        include_committed_corpse_count: true,
    };
    let ids = MoveIds {
        transaction: id(200),
        event: id(201),
        fresh: id(202),
    };
    plan_quick_loot(
        carried,
        QuickLootFacts {
            character: CharacterId::from_bytes(id(LOOTER)).expect("character"),
            settings,
            limit,
            corpses,
        },
        ask,
        &Content,
        |_| true,
        ids,
    )
}

fn plan_all(settings: &DurableQuickLootSettings) -> Option<PlannedQuickLoot> {
    plan_with(&carried("bag"), settings, u64::MAX, &corpses(), None)
}

fn total(inventory: &ItemUseInventory, key: &str) -> u32 {
    inventory
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .chain(inventory.nested.iter().map(|(_, entry)| entry))
        .filter(|entry| entry.item.definition.production_key == key)
        .map(|entry| entry.item.quantity)
        .sum()
}

fn told(planned: &PlannedQuickLoot) -> (Vec<([u8; 16], bool)>, Option<u32>) {
    let result = wire::decode_quick_loot_result(&planned.result).expect("result");
    (
        result
            .items
            .iter()
            .map(|item| (item.item, item.accepted))
            .collect(),
        result.committed_corpse_count,
    )
}

#[test]
fn everything_wanted_leaves_all_corpses_in_one_plan() {
    let settings = DurableQuickLootSettings {
        unassigned_target: Recipient::Container(id(2)),
        ..Default::default()
    };
    let planned = plan_all(&settings).expect("planned");
    assert_eq!(total(&planned.after, "arrow"), 160);
    assert_eq!(total(&planned.after, "rune"), 1);
    assert!(planned.after.nested.iter().all(|(bag, _)| *bag == id(2)));
    assert!(planned.left.iter().all(|corpse| corpse.entries.is_empty()));
    let ids = planned.left.iter().map(|corpse| corpse.corpse);
    assert!(ids.eq([id(50), id(60)]));
    assert_eq!(
        told(&planned),
        (
            vec![(id(51), true), (id(52), true), (id(61), true)],
            Some(2)
        )
    );
    // The two stacks filled one, and the save checks what every touched stack holds.
    assert_eq!(
        planned.stacks.iter().map(|(_, held)| held).sum::<u32>(),
        101
    );
    for touched in [2, 50, 51, 52, 60, 61] {
        assert!(planned.touches().contains(&id(touched)));
    }
}

#[test]
fn an_unwanted_item_stays_in_its_corpse() {
    let settings = DurableQuickLootSettings {
        skipped_items: ["arrow".to_owned()].into(),
        ..Default::default()
    };
    let planned = plan_all(&settings).expect("planned");
    assert_eq!(total(&planned.after, "arrow"), 60);
    let left: Vec<_> = planned
        .left
        .iter()
        .map(|corpse| corpse.entries.len())
        .collect();
    assert_eq!(left, [1, 1]);
    assert_eq!(
        told(&planned),
        (
            vec![(id(51), false), (id(52), true), (id(61), false)],
            Some(1)
        )
    );
}

#[test]
fn a_click_empties_the_corpse_that_it_names() {
    let settings = DurableQuickLootSettings::default();
    let known = corpses();
    let one = known.get(1..).expect("the second corpse");
    let before = carried("bag");
    let planned = plan_with(&before, &settings, u64::MAX, one, Some(id(60))).expect("planned");
    assert_eq!(told(&planned), (vec![(id(61), true)], Some(1)));
    assert!(plan_with(&before, &settings, u64::MAX, one, Some(id(50))).is_none());
}

#[test]
fn the_transaction_decides_what_memory_cannot() {
    let settings = DurableQuickLootSettings::default();
    let before = carried("bag");
    let refused = |limit, corpses: &[(Arc<CorpseCopy>, bool)]| {
        plan_with(&before, &settings, limit, corpses, None).is_none()
    };
    assert!(!refused(u64::MAX, &rune()));
    assert!(refused(u64::MAX, &corpses()), "no room for the last arrows");
    assert!(refused(1, &rune()), "too heavy");
    assert!(refused(u64::MAX, &[]), "nothing in reach");
    assert!(refused(u64::MAX, &[corpse(50, Vec::new())]), "nothing left");
    // The backpack has one free slot.
    let many = [corpse(
        50,
        vec![entry(51, "rune", 1, 1), entry(52, "sword", 1, 2)],
    )];
    assert!(refused(u64::MAX, &many), "no room for the second");
    let stranger = CorpseCopy::for_test(id(50), id(41), vec![entry(51, "rune", 1, 1)]);
    let stranger = Arc::new(stranger);
    assert!(refused(u64::MAX, &[(Arc::clone(&stranger), false)]));
    assert!(!refused(u64::MAX, &[(stranger, true)]));
}

#[test]
fn a_target_by_category_or_the_gold_pouch_goes_to_the_transaction() {
    let category = DurableQuickLootSettings {
        category_targets: [(LootCategory::Gold, Recipient::MainContainer)].into(),
        ..Default::default()
    };
    let refused = |bag: &str, settings: &DurableQuickLootSettings| {
        plan_with(&carried(bag), settings, u64::MAX, &rune(), None).is_none()
    };
    assert!(refused("bag", &category));
    let pouch = DurableQuickLootSettings {
        unassigned_target: Recipient::Container(id(2)),
        ..Default::default()
    };
    assert!(refused(GOLD_POUCH, &pouch));
    assert!(!refused("bag", &pouch), "an ordinary bag is planned");
}
