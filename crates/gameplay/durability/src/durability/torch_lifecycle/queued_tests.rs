#![allow(clippy::expect_used)]
use super::*;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{BackpackEntry, CharacterBackpack, InventoryItem};
use crate::foundation::{CommandId, GameSessionId};

const TORCH: [u8; 16] = [7; 16];
const HOUR: Duration = Duration::from_secs(3_600);

fn torch(stage: u16) -> InventoryItem {
    InventoryItem {
        item_instance_id: TORCH,
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("{KEY}{stage}"),
            revision_ref: "definition-r1".into(),
        },
        quantity: 1,
    }
}

/// A torch in the main backpack with `time` left.
fn carried(stage: u16, time: Option<TorchTime>) -> ItemUseInventory {
    let mut backpack = torch(2854);
    backpack.item_instance_id = [1; 16];
    ItemUseInventory {
        content_revision: "c".into(),
        ruleset_revision: "r".into(),
        equipment: Vec::new(),
        backpack: Some(CharacterBackpack {
            backpack,
            entries: vec![BackpackEntry {
                item: torch(stage),
                placement_ordinal: 4,
            }],
            fluids: Default::default(),
        }),
        nested: Vec::new(),
        keys: Vec::new(),
        fluids: Default::default(),
        bound: Default::default(),
        timed: Default::default(),
        torches: time.map(|time| (TORCH, time)).into_iter().collect(),
    }
}

fn plan(carried: &ItemUseInventory, now: Instant) -> Option<(QueuedTorch, ItemUseInventory)> {
    let mut session = [0; 16];
    (session[0], session[6], session[8]) = (1, 0x70, 0x80);
    let command = CommandRef::new(
        GameSessionId::decode(&session).expect("a session"),
        CommandId::new(1).expect("a command"),
    );
    plan_torch(carried, TORCH, (command, vec![1]), [2; 16], now)
}

/// The stage and the time of the torch after a use at `now`.
fn used(carried: &ItemUseInventory, now: Instant) -> Option<(ItemUseInventory, u16, TorchTime)> {
    let (_, after) = plan(carried, now)?;
    let entry = after.backpack.as_ref()?.entries.first()?;
    let stage = stage(&entry.item.definition.production_key)?;
    let time = *after.torches.get(&TORCH)?;
    Some((after, stage, time))
}

#[test]
fn a_torch_burns_only_between_its_two_uses() {
    let start = Instant::now();
    let left = Duration::from_secs(300);
    let unlit = carried(2922, Some(TorchTime::Out { left }));
    let (lit, stage, time) = used(&unlit, start).expect("the torch is lit");
    let until = start + left;
    assert_eq!((stage, time), (2923, TorchTime::Burns { until }));

    let later = start + Duration::from_secs(7);
    let (out, stage, time) = used(&lit, later).expect("the torch is put out");
    let left = Duration::from_secs(293);
    assert_eq!((stage, time), (2922, TorchTime::Out { left }));

    // It loses nothing while it is out.
    let much_later = later + HOUR;
    let (_, stage, time) = used(&out, much_later).expect("the torch is lit again");
    let until = much_later + left;
    assert_eq!((stage, time), (2923, TorchTime::Burns { until }));
}

#[test]
fn the_save_gets_the_torch_as_memory_saw_it() {
    let now = Instant::now();
    let left = Duration::from_secs(600);
    let (queued, _) = plan(&carried(2920, Some(TorchTime::Out { left })), now).expect("a plan");
    assert_eq!(queued.before, format!("{KEY}2920"));
    assert_eq!((queued.item, queued.transaction), (TORCH, [2; 16]));
    assert_eq!((queued.at, queued.intent), (now, vec![1]));
}

#[test]
fn the_end_of_a_stage_is_left_to_its_deadline() {
    let now = Instant::now();
    let burns = |left| {
        let until = now + left;
        carried(2921, Some(TorchTime::Burns { until }))
    };
    let instant = Duration::from_millis(1);
    assert!(plan(&burns(ENDS + instant), now).is_some());
    assert!(plan(&burns(ENDS), now).is_none());
    assert!(plan(&burns(instant), now + HOUR).is_none());
    let left = HOUR;
    assert!(plan(&carried(2926, Some(TorchTime::Out { left })), now).is_none());
}

#[test]
fn a_torch_that_memory_does_not_know_is_left_to_its_owner() {
    let now = Instant::now();
    let left = HOUR;
    let known = carried(2920, Some(TorchTime::Out { left }));
    assert!(plan(&known, now).is_some());
    assert!(plan(&carried(2920, None), now).is_none());
    // Its time does not fit its stage.
    assert!(plan(&carried(2921, Some(TorchTime::Out { left })), now).is_none());
    // Worn, or in a bag in the backpack.
    let taken = |carried: &ItemUseInventory| {
        let mut taken = carried.clone();
        let entry = taken.backpack.as_mut().and_then(|bag| bag.entries.pop());
        (taken, entry.expect("the torch"))
    };
    let (mut worn, entry) = taken(&known);
    worn.equipment.push(entry.item);
    assert!(plan(&worn, now).is_none());
    let (mut nested, entry) = taken(&known);
    nested.nested.push(([3; 16], entry));
    assert!(plan(&nested, now).is_none());
}
