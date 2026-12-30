//! The plan of an equip from memory against the rules of the writer that saves it.
#![allow(clippy::expect_used)]
use super::super::super::item_transfer::CharacterBackpack;
use super::*;
use crate::domain::timed_item::TimedValues;
use oteryn_gameplay_domain::domain::equipment_policy_abi::{SLOTS, policy_registration};

const CONTENT: [u8; 32] = [9; 32];
const IDS: WornMoveIds = WornMoveIds {
    session: [0xE0; 16],
    transaction: [0xE1; 16],
    event: [0xE2; 16],
};
const BAG: [u8; 16] = [0xBA; 16];
const FACTS: WearFacts = WearFacts {
    tier: 2,
    state_revision: 7,
    bare: true,
    time: None,
};

/// Items by their keys: `sword` (hand 1), `shield` (hand 2), `bow` (both hands), `plate` (level 50, knights), `coin` (a stack for a hand), `torch` (it burns), and for the
/// ring slot `life` (it runs out while it is worn) and `charm` (it has charges as well).
struct Gear;

impl policy_registration::Registered for Gear {}
impl EquipmentPolicyLookup for Gear {
    fn source_digest(&self) -> [u8; 32] {
        CONTENT
    }
    fn equipment_policy(&self, key: &str, _: &str) -> Option<QualifiedEquipmentPolicy> {
        let claim = |slots: &[u8], level, vocations: &[EquipmentBaseVocation]| EquipmentClaims {
            slots: slots.to_vec(),
            groups: vec![format!("group.{}", slots.first().copied().unwrap_or(0))],
            level,
            vocations: vocations.to_vec(),
        };
        let (own, claimed): (&[u8], _) = match key {
            "sword" | "axe" | "coin" | "torch" => (&[5][..], claim(&[5], 0, &[])),
            "shield" => (&[6][..], claim(&[6], 0, &[])),
            "bow" => (&[5][..], claim(&[5, 6], 0, &[])),
            "plate" => (&[4][..], claim(&[4], 50, &[EquipmentBaseVocation::Knight])),
            "life" | "charm" => (&[8][..], claim(&[8], 0, &[])),
            "bag" => (&[][..], claim(&[3], 0, &[])),
            _ => return None,
        };
        let claims = SLOTS
            .into_iter()
            .map(|slot| {
                let fits = own.contains(&slot);
                (
                    slot,
                    if fits {
                        Ok(claimed.clone())
                    } else {
                        Err("slot")
                    },
                )
            })
            .collect();
        let capacity = (key == "bag").then_some(20);
        QualifiedEquipmentPolicy::from_qualified_content(CONTENT, claims, capacity)
    }
}
impl EquipmentMoveContent for Gear {
    fn full_timed_values(&self, definition: &TypedDefinitionRef) -> Option<TimedValues> {
        let charges = match &*definition.production_key {
            "life" => None,
            "charm" => Some(3),
            _ => return None,
        };
        TimedValues::new(charges, Some(1_000)).ok()
    }
    fn is_plain_item(&self, key: &str, _: &str) -> bool {
        key != "bag"
    }
    fn is_timed_item(&self, key: &str, _: &str) -> bool {
        key == "torch"
    }
    fn supports_absolute_deadline(&self, _: &str, _: &str) -> bool {
        false
    }
    fn equipment_stack_class(&self, key: &str, _: &str) -> ItemStackClass {
        if key == "coin" {
            return ItemStackClass::Stackable {
                proven_maximum: None,
            };
        }
        ItemStackClass::NonStackable
    }
}

fn definition(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "1".into(),
    }
}

fn item(tag: u8, key: &str) -> InventoryItem {
    InventoryItem {
        item_instance_id: [tag; 16],
        definition: definition(key),
        quantity: 1,
    }
}

/// `bag` lies in the main backpack, the first item at the place 11. `on` is worn.
fn character(bag: &[(u8, &str)], on: &[(u8, u8, &str)]) -> (ItemUseInventory, EquipmentSnapshot) {
    let mut entries: Vec<_> = bag
        .iter()
        .zip(11_u64..)
        .map(|((tag, key), placement_ordinal)| BackpackEntry {
            item: item(*tag, key),
            placement_ordinal,
        })
        .collect();
    entries.reverse();
    let carried = ItemUseInventory {
        content_revision: "c".into(),
        ruleset_revision: "r".into(),
        equipment: on.iter().map(|(_, tag, key)| item(*tag, key)).collect(),
        backpack: Some(CharacterBackpack {
            backpack: InventoryItem {
                item_instance_id: BAG,
                ..item(0, "bag")
            },
            entries,
            fluids: Default::default(),
        }),
        nested: Vec::new(),
        keys: Vec::new(),
        fluids: Default::default(),
        bound: Default::default(),
        timed: Default::default(),
        torches: Default::default(),
    };
    let worn = EquipmentSnapshot {
        character: [1; 16],
        content_digest: CONTENT,
        character_revision: 1,
        revision: 4,
        combat_mode: None,
        items: on
            .iter()
            .map(|(slot, tag, key)| EquippedItem {
                tier: 0,
                slot: *slot,
                item_instance_id: [*tag; 16],
                definition: definition(key),
                quantity: 1,
                state_revision: 3,
                wear: None,
            })
            .collect(),
    };
    (carried, worn)
}

fn on(tag: u8, slot: u8) -> EquipmentMove {
    EquipmentMove {
        item: [tag; 16],
        from_slot: None,
        to_slot: Some(slot),
    }
}

fn off(tag: u8, slot: u8) -> EquipmentMove {
    EquipmentMove {
        item: [tag; 16],
        from_slot: Some(slot),
        to_slot: None,
    }
}

fn plan(
    (carried, worn): &(ItemUseInventory, EquipmentSnapshot),
    request: EquipmentMove,
) -> Option<PlannedWornMove> {
    let knight = || Some((60, "elite_knight"));
    plan_worn_move(
        (carried, worn),
        &Gear,
        (request, Some(FACTS)),
        knight,
        || Some(IDS),
    )
}

fn places(carried: &ItemUseInventory) -> Vec<(u8, u64)> {
    carried
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .map(|entry| (entry.item.item_instance_id[0], entry.placement_ordinal))
        .collect()
}

fn slots(worn: &EquipmentSnapshot) -> Vec<(u8, u8, u64)> {
    worn.items
        .iter()
        .map(|item| (item.slot, item.item_instance_id[0], item.state_revision))
        .collect()
}

#[test]
fn an_equip_moves_the_item_from_the_backpack_into_the_free_slot() {
    let before = character(&[(1, "sword"), (2, "axe")], &[(6, 3, "shield")]);
    let planned = plan(&before, on(1, 5)).expect("equip");
    assert_eq!(slots(&planned.worn), [(5, 1, 8), (6, 3, 3)]);
    assert_eq!(planned.worn.items[0].tier, FACTS.tier);
    assert_eq!(planned.worn.revision, before.1.revision + 1);
    assert_eq!(places(&planned.carried), [(2, 12)]);
    assert!(same_gear(&planned.carried, &planned.worn));
    assert_eq!(planned.moved(), [[1; 16]]);
    assert_eq!(
        (planned.prepared.ordinal, planned.prepared.replaced),
        (11, None)
    );
}

#[test]
fn a_swap_puts_the_old_item_behind_the_last_entry() {
    let before = character(&[(1, "sword"), (2, "axe")], &[(5, 3, "axe")]);
    let planned = plan(&before, on(1, 5)).expect("swap");
    assert_eq!(slots(&planned.worn), [(5, 1, 8)]);
    assert_eq!(places(&planned.carried), [(3, 13), (2, 12)]);
    assert_eq!(planned.moved(), [[1; 16], [3; 16]]);
    assert_eq!(planned.prepared.replaced, Some(([3; 16], 13)));
    // The incoming item was the last one. The old item goes behind the place it had.
    let planned = plan(&before, on(2, 5)).expect("swap of the newest");
    assert_eq!(places(&planned.carried), [(3, 13), (1, 11)]);
}

#[test]
fn an_unequip_needs_room_in_the_backpack() {
    let entries = |count: u8| (0..count).map(|at| (at + 10, "axe")).collect::<Vec<_>>();
    let before = character(&entries(19), &[(5, 1, "sword")]);
    let planned = plan(&before, off(1, 5)).expect("unequip");
    assert!(planned.worn.items.is_empty());
    assert_eq!(places(&planned.carried).first(), Some(&(1, 30)));
    assert_eq!(planned.moved(), [[1; 16]]);
    assert!(plan(&character(&entries(20), &[(5, 1, "sword")]), off(1, 5)).is_none());
    // It is worn in another slot, or not at all.
    assert!(plan(&before, off(1, 6)).is_none());
    assert!(plan(&before, off(10, 5)).is_none());
}

#[test]
fn what_the_owner_would_refuse_has_no_plan() {
    let bag = [
        (1, "bow"),
        (2, "shield"),
        (4, "torch"),
        (5, "coin"),
        (6, "bag"),
        (7, "sword"),
    ];
    // Two hands against one hand, both ways round.
    assert!(plan(&character(&bag, &[(6, 3, "shield")]), on(1, 5)).is_none());
    assert!(plan(&character(&bag, &[(5, 3, "bow")]), on(2, 6)).is_none());
    // Taking the bow's own place is a swap.
    assert!(plan(&character(&bag, &[(5, 3, "bow")]), on(7, 5)).is_some());
    let free = character(&bag, &[]);
    assert!(plan(&free, on(1, 6)).is_none(), "not a slot of this item");
    assert!(plan(&free, on(4, 5)).is_none(), "it burns");
    assert!(plan(&free, on(6, 3)).is_none(), "a container");
    assert!(plan(&free, on(9, 5)).is_none(), "not in the backpack");
    // Two stacks of one kind do not change places. The writer says so too.
    assert!(plan(&character(&bag, &[(5, 3, "coin")]), on(5, 5)).is_none());
    // What burns is not taken off here, and does not make room either.
    let burning = character(&bag, &[(5, 3, "torch")]);
    assert!(plan(&burning, off(3, 5)).is_none());
    assert!(plan(&burning, on(7, 5)).is_none());
    // A bound item, a stale copy of the gear, and other rules than those it was read under.
    let mut bound = character(&bag, &[]);
    bound.0.bound.insert([7; 16]);
    assert!(plan(&bound, on(7, 5)).is_none());
    let mut stale = character(&bag, &[(6, 3, "shield")]);
    stale.1.items.clear();
    assert!(plan(&stale, on(7, 5)).is_none());
    let mut other = character(&bag, &[]);
    other.1.content_digest = [8; 32];
    assert!(plan(&other, on(7, 5)).is_none());
}

#[test]
fn an_item_with_an_imbuement_or_without_known_facts_stays_with_its_owner() {
    let (carried, worn) = character(&[(1, "sword")], &[]);
    let imbued = WearFacts {
        bare: false,
        time: Some(500),
        ..FACTS
    };
    for facts in [None, Some(imbued)] {
        let request = (on(1, 5), facts);
        assert!(plan_worn_move((&carried, &worn), &Gear, request, || None, || Some(IDS)).is_none());
    }
}

/// What a worn item has left goes with it, and the clock starts at the move.
#[test]
fn an_item_that_runs_out_starts_with_the_move() {
    let (carried, worn) = character(&[(1, "life"), (2, "charm")], &[]);
    let with = |tag, facts| {
        let request = (on(tag, 8), Some(facts));
        plan_worn_move((&carried, &worn), &Gear, request, || None, || Some(IDS))
    };
    let wear = |planned: PlannedWornMove| planned.worn.items[0].wear.expect("wear");
    let first = wear(with(1, FACTS).expect("a new one"));
    assert_eq!(first.placement, IDS.transaction);
    assert_eq!(first.placement_session, Some(IDS.session));
    assert_eq!(first.stored_remaining_ms, None, "the full time");
    let left = |time| WearFacts {
        bare: false,
        time,
        ..FACTS
    };
    let used = wear(with(1, left(Some(400))).expect("a used one"));
    assert_eq!(used.stored_remaining_ms, Some(Some(400)));
    // It has ended, or it has an imbuement. Charges are counted by their owner.
    assert!(with(1, left(Some(0))).is_none());
    assert!(with(1, left(None)).is_none());
    assert!(with(2, FACTS).is_none());
}

#[test]
fn a_swap_names_what_it_puts_on_and_takes_off() {
    let before = character(&[(1, "life")], &[(8, 3, "life"), (5, 4, "sword")]);
    let swapped = plan(&before, on(1, 8)).expect("swap");
    assert_eq!(swapped.put_on(), Some([1; 16]));
    assert_eq!(swapped.taken_off(), Some([3; 16]));
    assert_eq!(swapped.transaction(), IDS.transaction);
    let off = plan(&before, off(3, 8)).expect("unequip");
    assert_eq!((off.put_on(), off.taken_off()), (None, Some([3; 16])));
}

#[test]
fn level_and_vocation_are_asked_only_when_the_item_needs_them() {
    let (carried, worn) = character(&[(1, "plate"), (2, "sword")], &[]);
    let with = |request, wearer: Option<(u64, &'static str)>| {
        let gear = (&carried, &worn);
        plan_worn_move(gear, &Gear, (request, Some(FACTS)), || wearer, || Some(IDS)).is_some()
    };
    assert!(with(on(1, 4), Some((50, "knight"))));
    assert!(with(on(1, 4), Some((50, "elite_knight"))));
    assert!(!with(on(1, 4), Some((49, "knight"))));
    assert!(!with(on(1, 4), Some((50, "druid"))));
    assert!(!with(on(1, 4), Some((50, "an unknown one"))));
    assert!(!with(on(1, 4), None));
    assert!(with(on(2, 5), None));
}

#[test]
fn the_save_refuses_other_places_than_memory_showed() {
    let prepared = PreparedWornMove {
        transaction: IDS.transaction,
        event: IDS.event,
        ordinal: 11,
        replaced: Some(([3; 16], 13)),
    };
    assert_eq!(
        prepared.ids(Some(11), Some(([3; 16], 13))).ok(),
        Some((IDS.transaction, IDS.event))
    );
    for (ordinal, replaced) in [
        (None, Some(([3; 16], 13))),
        (Some(12), Some(([3; 16], 13))),
        (Some(11), None),
        (Some(11), Some(([4; 16], 13))),
        (Some(11), Some(([3; 16], 14))),
    ] {
        assert!(prepared.ids(ordinal, replaced).is_err());
    }
}

fn press(key: &str, upgrade_tier: Option<u8>) -> HotkeyPress {
    HotkeyPress {
        definition: definition(key),
        slot: 5,
        upgrade_tier,
        carried: true,
    }
}

#[test]
fn a_press_takes_off_the_worn_copy_and_never_the_copy_of_another_tier() {
    // A spare in the bag changes nothing.
    let (_, worn) = character(&[(1, "sword")], &[(5, 3, "sword")]);
    assert_eq!(press("sword", None).worn_match(&worn), Some([3; 16]));
    assert_eq!(press("sword", Some(0)).worn_match(&worn), Some([3; 16]));
    assert_eq!(press("sword", Some(2)).worn_match(&worn), None);
    assert_eq!(press("axe", None).worn_match(&worn), None);
    let other_hand = character(&[], &[(6, 3, "sword")]).1;
    assert_eq!(press("sword", None).worn_match(&other_hand), None);
}

#[test]
fn a_press_that_chooses_an_item_in_a_bag_has_no_plan() {
    // The newest entry is the bag, and what lies in it comes before the older sword.
    let mut before = character(&[(1, "sword"), (6, "bag")], &[]);
    let nested = BackpackEntry {
        item: item(7, "sword"),
        placement_ordinal: 1,
    };
    before.0.nested.push(([6; 16], nested));
    let sword = press("sword", None);
    assert_eq!(sword.carried_matches(&before.0), [[7; 16], [1; 16]]);
    assert!(plan(&before, on(7, 5)).is_none());
    before.0.nested.clear();
    assert_eq!(sword.carried_matches(&before.0), [[1; 16]]);
    assert!(plan(&before, on(1, 5)).is_some());
}

#[test]
fn only_a_carried_press_uses_the_container_that_the_player_chose() {
    use super::super::super::character_quick_loot::DurableQuickLootSettings;
    use oteryn_gameplay_items::quick_loot::{LootCategory, Recipient};
    let sword = press("sword", None);
    let mut settings = DurableQuickLootSettings::default();
    assert!(sword.returns_to(&settings, BAG));
    settings.unassigned_target = Recipient::Container([6; 16]);
    assert!(!sword.returns_to(&settings, BAG));
    let direct = HotkeyPress {
        carried: false,
        ..press("sword", None)
    };
    assert!(direct.returns_to(&settings, BAG));
    // The category of equipment comes first, and the main backpack is no other container.
    let main = Recipient::Container(BAG);
    settings
        .category_targets
        .insert(LootCategory::Equipment, main);
    assert!(sword.returns_to(&settings, BAG));
}

#[test]
fn the_receipt_keeps_the_words_of_a_press() {
    let resolved = on(1, 5);
    assert_eq!(
        press("sword", Some(2)).intent(resolved),
        EquipmentIntent::Hotkey {
            definition: definition("sword"),
            slot: 5,
            upgrade_tier: Some(2),
        }
    );
    let direct = HotkeyPress {
        carried: false,
        ..press("sword", None)
    };
    assert_eq!(
        direct.intent(resolved),
        EquipmentIntent::HotkeyMove {
            item: [1; 16],
            from_slot: None,
            to_slot: Some(5),
        }
    );
}
