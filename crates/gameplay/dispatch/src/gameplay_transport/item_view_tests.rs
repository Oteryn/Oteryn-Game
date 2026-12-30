#![allow(clippy::expect_used)]

use super::*;
use crate::durability::item_transfer::{BackpackEntry, InventoryItem};
use oteryn_protocol_oteryn::item_view::{decode_character_inventory, decode_open_container};

const fn at(x: i32, y: i32, floor: i16) -> ActorPosition {
    ActorPosition { x, y, floor }
}

fn instance(n: u16) -> ItemKey {
    let mut id = [0xA5; 16];
    id[..2].copy_from_slice(&n.to_be_bytes());
    ItemKey::Instance(id)
}

fn corpse(n: u8) -> ItemKey {
    ItemKey::Entity([n; ENTITY_IDENTITY_BYTES])
}

fn item(key: ItemKey) -> ViewItem {
    ViewItem {
        appearance_id: 0,
        key,
        item_definition_ref: NonZeroU32::new(2854).expect("fixture"),
        count: NonZeroU32::new(1).expect("fixture"),
        sub_type: 0,
    }
}

fn inventory(entries: &[u16]) -> InventoryItems {
    InventoryItems {
        main_backpack: Some(item(instance(0))),
        entries: entries.iter().map(|n| item(instance(*n))).collect(),
        equipment: Vec::new(),
    }
}

fn observe(
    actor: ActorPosition,
    position: ActorPosition,
    contents: &[u16],
) -> ItemTargetObservation {
    ItemTargetObservation {
        actor,
        target: UseItemTarget::Corpse {
            position,
            contents: contents.iter().map(|n| item(instance(*n))).collect(),
        },
    }
}

fn handle(n: u64) -> ItemHandle {
    ItemHandle::new(n).expect("fixture")
}

/// A picture that names an item twice was refused, and every later login ended with it.
#[test]
fn a_picture_with_a_repeated_item_or_slot_still_lets_the_character_in() {
    let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_equip_drop();
    let mut repeated = inventory(&[1, 2, 1, 0, 3]);
    repeated.equipment = vec![
        (EquipmentSlot::Legs, item(instance(4))),
        (EquipmentSlot::Head, item(instance(3))),
        (EquipmentSlot::Head, item(instance(5))),
    ];
    let snapshot = view.snapshot(repeated, None).expect("the join goes on");
    let shown = oteryn_protocol_oteryn::item_view::decode_character_inventory_with_equip_drop(
        &snapshot[0].payload,
        true,
    )
    .expect("a valid picture");
    assert_eq!(shown.entries.len(), 2);
    let slots: Vec<_> = shown.equipment.iter().map(|worn| worn.slot).collect();
    assert_eq!(slots, [EquipmentSlot::Head, EquipmentSlot::Legs]);
}

#[test]
fn live_handles_are_bounded_at_max_and_refused_at_max_plus_one() {
    let mut table = ItemHandleTable::default();
    let keys: Vec<ItemKey> = (0..=MAX_LIVE_ITEM_HANDLES as u16).map(instance).collect();
    table
        .replace(View::Inventory, &keys[..MAX_LIVE_ITEM_HANDLES])
        .expect("fixture");
    assert_eq!(table.live(), MAX_LIVE_ITEM_HANDLES);
    // One more in another view is refused and changes nothing.
    assert_eq!(
        table.replace(View::Container, &keys[MAX_LIVE_ITEM_HANDLES..]),
        Err(ItemViewError::LimitExceeded)
    );
    assert_eq!(table.live(), MAX_LIVE_ITEM_HANDLES);
    assert_eq!(table.last_issued(), MAX_LIVE_ITEM_HANDLES as u64);
    // An item already live in another view costs no extra handle.
    table.replace(View::Container, &keys[..1]).expect("fixture");
    assert_eq!(table.live(), MAX_LIVE_ITEM_HANDLES);
    assert_eq!(
        table.replace(View::Inventory, &keys),
        Err(ItemViewError::LimitExceeded)
    );
}

#[test]
fn the_map_view_raises_the_bound_by_mapw_rl_04_and_refuses_one_more() {
    use oteryn_protocol_oteryn::item_view::MAX_LIVE_ITEM_HANDLES_MAP_VIEW;
    assert_eq!(MAX_LIVE_ITEM_HANDLES_MAP_VIEW, 1_339);
    for (table, bound) in [
        (ItemHandleTable::default().with_map_view(), 1_339),
        (
            ItemHandleTable::default()
                .with_container_tree()
                .with_map_view(),
            1_675,
        ),
    ] {
        let mut table = table;
        assert_eq!(table.limit(), bound);
        let keys: Vec<ItemKey> = (0..=bound as u16).map(instance).collect();
        let (others, map) = keys[..bound].split_at(bound - MAX_MAP_VIEW_HANDLES);
        table.replace(View::Inventory, others).expect("fixture");
        table.replace(View::Map, map).expect("fixture");
        assert_eq!(table.live(), bound);
        // One more in any view is refused and changes nothing.
        assert_eq!(
            table.replace(View::Spatial, &keys[bound..]),
            Err(ItemViewError::LimitExceeded)
        );
        assert_eq!(table.live(), bound);
    }
    // Without capability 18 the map's handles count against the old bound.
    let mut table = ItemHandleTable::default();
    let keys: Vec<ItemKey> = (0..=MAX_LIVE_ITEM_HANDLES as u16).map(instance).collect();
    assert_eq!(
        table.replace(View::Map, &keys),
        Err(ItemViewError::LimitExceeded)
    );
}

#[test]
fn a_map_view_that_does_not_encode_leaves_the_table_unchanged() {
    let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
    let first = [instance(1), instance(2)];
    view.map_view(&first, |_| Ok(())).expect("fixture");
    let before = view.table().handle(&instance(1));
    assert_eq!(
        view.map_view(&[instance(3)], |_| Err::<(), _>(ItemViewError::Encode)),
        Err(ItemViewError::Encode)
    );
    assert_eq!(view.table().handle(&instance(1)), before);
    assert_eq!(view.table().handle(&instance(3)), None);
    assert_eq!(view.table().live(), 2);
}

#[test]
fn browse_refresh_with_conflicting_tile_reads_preserves_every_previous_handle()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::gameplay_transport::container_view::{
        ContainerObservation, ContainerPlan, ContainerViewState,
    };
    use oteryn_protocol_oteryn::browse_field::BrowseFieldIntent;
    use oteryn_protocol_oteryn::container_tree::ContainerViewOutcome;
    use oteryn_protocol_oteryn::item_view::WorldTilePosition;

    let first = WorldTilePosition {
        x: 300,
        y: 300,
        floor: 7,
    };
    let second = WorldTilePosition { x: 301, ..first };
    let field = |position: WorldTilePosition| ItemKey::BrowseField {
        x: position.x,
        y: position.y,
        floor: position.floor,
    };
    let observed = |position, values: &[u16]| ContainerObservation::BrowseField {
        position,
        entries: values.iter().map(|id| item(instance(*id))).collect(),
        lease: None,
    };
    let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_browse_field();
    let mut state = ContainerViewState::default().with_browse_field();
    for (position, contents) in [(first, 1), (second, 2)] {
        let ContainerPlan::Observe(pending) =
            state.plan_browse(BrowseFieldIntent::Open { position })
        else {
            return Err("open must observe the tile".into());
        };
        let (outcome, delta) = state
            .apply(&mut view, pending, Some(observed(position, &[contents])))
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(outcome, ContainerViewOutcome::Opened);
        assert!(delta.is_some());
    }
    let before = view.continuity();
    let previous: Vec<_> = [field(first), field(second), instance(1), instance(2)]
        .into_iter()
        .map(|key| (key, view.table().handle(&key)))
        .collect();
    // The first tile was read before another player's pickup and drop; the second after it.
    // A duplicate is refused, while a removed old item and a newly observed item test rollback.
    let delta = state
        .refresh(
            &mut view,
            &[
                (field(first), Some(observed(first, &[1, 3]))),
                (field(second), Some(observed(second, &[1]))),
            ],
        )
        .map_err(|error| format!("{error:?}"))?;
    assert!(delta.is_none());
    assert_eq!(view.continuity(), before);
    for (key, previous) in previous {
        let handle = previous.ok_or("previous handle")?;
        assert_eq!(view.table().handle(&key), Some(handle));
        assert_eq!(view.resolve(handle), Some(key));
    }
    assert!(view.table().handle(&instance(3)).is_none());
    assert_eq!(view.table().live(), 4);
    assert_eq!(state.open_views(), 2);
    Ok(())
}

#[test]
fn browse_tree_revision_exhaustion_rolls_back_new_handles() {
    let continuity = ItemViewContinuity {
        views_revision: u64::MAX,
        ..ItemViewContinuity::default()
    };
    let mut view = SessionItemView::resume(continuity).with_browse_field();
    assert_eq!(
        view.tree_delta(&[instance(1)], |_| Ok(Vec::new())),
        Err(ItemViewError::Exhausted)
    );
    assert_eq!(view.continuity(), continuity);
    assert_eq!(view.table().live(), 0);
    assert!(view.table().handle(&instance(1)).is_none());
}

#[test]
fn handles_are_monotonic_never_reused_and_stale_once_out_of_every_view() {
    let mut table = ItemHandleTable::default();
    table
        .replace(View::Inventory, &[instance(1), instance(2)])
        .expect("fixture");
    let first = table.handle(&instance(1)).expect("fixture");
    assert_eq!(first, handle(1));
    assert_eq!(table.handle(&instance(2)), Some(handle(2)));
    // In two views the handle is shared; leaving one keeps it live.
    table
        .replace(View::Container, &[instance(1)])
        .expect("fixture");
    table
        .replace(View::Inventory, &[instance(2)])
        .expect("fixture");
    assert_eq!(table.resolve(first), Some(instance(1)));
    // Leaving every view makes it stale; returning issues a new handle.
    table.replace(View::Container, &[]).expect("fixture");
    assert_eq!(table.resolve(first), None);
    table
        .replace(View::Container, &[instance(1)])
        .expect("fixture");
    assert_eq!(table.handle(&instance(1)), Some(handle(3)));
    assert_eq!(table.resolve(first), None);
    // The counter never wraps.
    let mut table = ItemHandleTable::starting_after(u64::MAX);
    assert_eq!(
        table.replace(View::Inventory, &[instance(1)]),
        Err(ItemViewError::Exhausted)
    );
    assert_eq!(table.live(), 0);
}

#[test]
fn domain_nine_shows_the_backpack_from_read_character_backpack_without_internal_ids() {
    let definition = |key: &str| TypedDefinitionRef {
        family: "item".to_owned(),
        production_key: key.to_owned(),
        revision_ref: "r1".to_owned(),
    };
    let stored = |id: u8, key: &str, quantity| InventoryItem {
        item_instance_id: [id; 16],
        definition: definition(key),
        quantity,
    };
    let backpack = CharacterBackpack {
        backpack: stored(1, "backpack", 1),
        entries: vec![
            BackpackEntry {
                item: stored(2, "gold", 7),
                placement_ordinal: 9,
            },
            BackpackEntry {
                item: stored(3, "sword", 1),
                placement_ordinal: 4,
            },
            BackpackEntry {
                item: stored(4, "vial", 1),
                placement_ordinal: 2,
            },
        ],
        // I10a: the vial holds mana fluid (Crystal `fluids.lua` sub-type 7).
        fluids: [([4; 16], 7)].into(),
    };
    let refs = |definition: &TypedDefinitionRef| match definition.production_key.as_str() {
        "backpack" => NonZeroU32::new(2854),
        "gold" => NonZeroU32::new(3031),
        "sword" => NonZeroU32::new(3264),
        "vial" => NonZeroU32::new(2874),
        _ => None,
    };
    let items = inventory_from_backpack(Some(&backpack), refs).expect("fixture");
    let mut view = SessionItemView::resume(ItemViewContinuity::default());
    let [nine, eleven] = view.snapshot(items, None).expect("fixture");
    assert_eq!(nine.domain_id, STATE_DOMAIN_CHARACTER_INVENTORY);
    assert_eq!(eleven.domain_id, STATE_DOMAIN_OPEN_CONTAINER);
    let shown = decode_character_inventory(&nine.payload).expect("fixture");
    let main = shown.main_backpack.expect("fixture");
    assert_eq!(
        (main.handle, main.item_definition_ref.get()),
        (handle(1), 2854)
    );
    let entries: Vec<_> = shown
        .entries
        .iter()
        .map(|entry| {
            (
                entry.handle.get(),
                entry.item_definition_ref.get(),
                entry.count.get(),
                entry.sub_type,
            )
        })
        .collect();
    assert_eq!(entries, [(2, 3031, 7, 0), (3, 3264, 1, 0), (4, 2874, 1, 7)]);
    // No instance id, placement key or row reaches the wire.
    for id in 1..=4_u8 {
        assert!(!nine.payload.windows(16).any(|window| window == [id; 16]));
    }
    assert!(
        decode_open_container(&eleven.payload)
            .expect("fixture")
            .entries
            .is_empty()
    );
    // No backpack is an empty view; an unmapped definition or an empty stack fails closed.
    assert_eq!(
        inventory_from_backpack(None, refs),
        Some(InventoryItems::default())
    );
    let mut unmapped = backpack.clone();
    unmapped.entries[0].item.definition = definition("unknown");
    assert_eq!(inventory_from_backpack(Some(&unmapped), refs), None);
    let mut empty = backpack;
    empty.entries[1].item.quantity = 0;
    assert_eq!(inventory_from_backpack(Some(&empty), refs), None);
}

#[test]
fn an_inventory_delta_follows_only_a_change_with_a_monotonic_revision() {
    let mut view = SessionItemView::resume(ItemViewContinuity::default());
    let [nine, _] = view.snapshot(inventory(&[1]), None).expect("fixture");
    assert_eq!(nine.revision, 1);
    assert_eq!(
        view.inventory_committed(inventory(&[1])).expect("fixture"),
        None
    );
    let delta = view
        .inventory_committed(inventory(&[2, 1]))
        .expect("fixture")
        .expect("fixture");
    assert_eq!((delta.domain_id, delta.from, delta.to), (9, 1, 2));
    let shown = decode_character_inventory(&delta.payload).expect("fixture");
    // The kept entry keeps its handle; the new one gets the next.
    let handles: Vec<u64> = shown
        .entries
        .iter()
        .map(|entry| entry.handle.get())
        .collect();
    assert_eq!(handles, [3, 2]);
    let delta = view
        .inventory_committed(inventory(&[]))
        .expect("fixture")
        .expect("fixture");
    assert_eq!((delta.from, delta.to), (2, 3));
    assert_eq!(view.resolve(handle(2)), None);
}

/// EQUIP-WIRE-1: under capability 12 domain 9 shows the occupied slots, each with a live handle
/// that an item keeps when it moves between the backpack and a slot.
#[test]
fn capability_12_shows_the_equipment_slots_and_an_item_keeps_its_handle_across_them() {
    let worn = |entries: &[u16], slots: &[(EquipmentSlot, u16)]| InventoryItems {
        equipment: slots
            .iter()
            .map(|(slot, n)| (*slot, item(instance(*n))))
            .collect(),
        ..inventory(entries)
    };
    let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_equip_drop();
    assert!(view.equip_drop());
    let [nine, _] = view
        .snapshot(
            worn(
                &[1, 2],
                &[(EquipmentSlot::Head, 3), (EquipmentSlot::Feet, 4)],
            ),
            None,
        )
        .expect("fixture");
    let shown = oteryn_protocol_oteryn::item_view::decode_character_inventory_with_equip_drop(
        &nine.payload,
        true,
    )
    .expect("fixture");
    let slots: Vec<EquipmentSlot> = shown.equipment.iter().map(|worn| worn.slot).collect();
    assert_eq!(slots, [EquipmentSlot::Head, EquipmentSlot::Feet]);
    let head = view.table().handle(&instance(3)).expect("live");
    assert_eq!(shown.equipment[0].item.handle, head);
    assert_eq!(view.resolve(head), Some(instance(3)));
    assert!(view.is_main_backpack(&instance(0)));
    assert!(view.is_backpack_entry(&instance(1)));
    assert!(!view.is_backpack_entry(&instance(3)));
    assert_eq!(view.equipped_slot(&instance(4)), Some(EquipmentSlot::Feet));
    assert_eq!(view.equipped_item(EquipmentSlot::Head), Some(instance(3)));
    assert_eq!(view.equipped_item(EquipmentSlot::Armor), None);
    // Unequip 3, equip 1: both keep their handles.
    let one = view.table().handle(&instance(1)).expect("live");
    view.inventory_committed(worn(
        &[2, 3],
        &[(EquipmentSlot::Armor, 1), (EquipmentSlot::Feet, 4)],
    ))
    .expect("fixture")
    .expect("delta");
    assert_eq!(view.table().handle(&instance(3)), Some(head));
    assert_eq!(view.table().handle(&instance(1)), Some(one));
    assert_eq!(view.equipped_slot(&instance(1)), Some(EquipmentSlot::Armor));
}

/// A full backpack of 26 slots and nine worn items are more than domain 9 carries. The player still
/// enters, and the next change is shown too.
#[test]
fn a_backpack_larger_than_the_view_never_ends_the_session() {
    let slots = EquipmentSlot::ALL;
    let worn = |entries: &[u16]| {
        let mut worn = inventory(entries);
        worn.equipment = slots
            .iter()
            .zip(200..)
            .map(|(slot, n)| (*slot, item(instance(n))))
            .collect();
        worn
    };
    let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_equip_drop();
    let full: Vec<u16> = (1..=26).collect();
    view.snapshot(worn(&full), None).expect("the login");
    assert!(view.is_backpack_entry(&instance(20)));
    assert!(!view.is_backpack_entry(&instance(21)));
    assert_eq!(view.equipped_item(slots[8]), Some(instance(208)));
    assert_eq!(view.inventory_committed(worn(&full)), Ok(None));
    view.inventory_committed(worn(&full[1..]))
        .expect("the next change")
        .expect("delta");
    assert!(view.is_backpack_entry(&instance(21)));
}

/// Without capability 12 a view with equipment does not encode, is never shown and leaves the
/// previous one in place.
#[test]
fn without_capability_12_equipment_is_never_shown() {
    let mut view = SessionItemView::resume(ItemViewContinuity::default());
    assert!(!view.equip_drop());
    view.snapshot(inventory(&[1]), None).expect("fixture");
    let mut worn = inventory(&[1]);
    worn.equipment = vec![(EquipmentSlot::Head, item(instance(3)))];
    assert_eq!(view.inventory_committed(worn), Err(ItemViewError::Encode));
    assert_eq!(view.table().handle(&instance(3)), None);
    assert_eq!(view.equipped_item(EquipmentSlot::Head), None);
    assert!(view.is_backpack_entry(&instance(1)));
}

#[test]
fn resume_carries_the_counter_and_revisions_and_every_older_handle_is_stale() {
    let mut first = SessionItemView::resume(ItemViewContinuity::default());
    first.snapshot(inventory(&[1, 2]), None).expect("fixture");
    first
        .inventory_committed(inventory(&[1, 2, 3]))
        .expect("fixture");
    let old = first.table().handle(&instance(1)).expect("fixture");
    let carried = first.continuity();
    assert_eq!(
        (
            carried.handle_counter,
            carried.inventory_revision,
            carried.container_revision
        ),
        (4, 2, 1)
    );
    for continuity in [carried, carried.across_channel_transfer()] {
        let mut next = SessionItemView::resume(continuity);
        // Before the snapshot no handle is live.
        assert_eq!(next.resolve(old), None);
        let [nine, eleven] = next.snapshot(inventory(&[1, 2, 3]), None).expect("fixture");
        assert!(nine.revision > carried.inventory_revision);
        assert!(eleven.revision > carried.container_revision);
        let shown = decode_character_inventory(&nine.payload).expect("fixture");
        assert!(shown.main_backpack.expect("fixture").handle.get() > carried.handle_counter);
        for entry in &shown.entries {
            assert!(entry.handle.get() > carried.handle_counter);
        }
        for old in 1..=carried.handle_counter {
            assert_eq!(next.resolve(handle(old)), None);
        }
    }
}

#[test]
fn spatial_objects_get_handles_and_lose_them_on_leaving() {
    use super::super::world_spatial::{EntityKind, EntityRef};
    let object = |n: u8| WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Corpse,
        entity: EntityRef {
            identity: [n; ENTITY_IDENTITY_BYTES],
            generation: 0,
        },
        position: at(10, 10, 7),
        detail: EntityDetail::Object {
            item_definition_ref: 4240,
            quantity: 1,
            item_handle: None,
        },
    };
    let mut view = SessionItemView::resume(ItemViewContinuity::default());
    let mut entities = [object(7), object(8)];
    view.attach_spatial_handles(&mut entities).expect("fixture");
    let handles: Vec<_> = entities
        .iter()
        .map(|entity| match entity.detail {
            EntityDetail::Object { item_handle, .. }
            | EntityDetail::ObjectWithAppearance { item_handle, .. } => item_handle,
            EntityDetail::Actor { .. } | EntityDetail::ActorWithIcons { .. } => None,
        })
        .collect();
    assert_eq!(handles, [Some(handle(1)), Some(handle(2))]);
    assert_eq!(view.resolve(handle(1)), Some(corpse(7)));
    let mut entities = [object(8)];
    view.attach_spatial_handles(&mut entities).expect("fixture");
    assert_eq!(view.resolve(handle(1)), None);
    assert_eq!(view.resolve(handle(2)), Some(corpse(8)));
}

#[test]
fn use_opens_a_corpse_in_reach_and_reports_every_disposition() {
    let mut view = SessionItemView::resume(ItemViewContinuity::default());
    view.snapshot(inventory(&[]), None).expect("fixture");
    let here = at(10, 10, 7);
    let (decision, delta) = view
        .open(corpse(7), observe(at(12, 10, 7), here, &[5]))
        .expect("fixture");
    assert_eq!((decision, delta), (OpenDecision::TooFar, None));
    let gone = ItemTargetObservation {
        actor: here,
        target: UseItemTarget::Gone,
    };
    assert_eq!(
        view.open(corpse(7), gone).expect("fixture"),
        (OpenDecision::StaleState, None)
    );
    let other = ItemTargetObservation {
        actor: here,
        target: UseItemTarget::NotACorpse,
    };
    assert_eq!(
        view.open(corpse(7), other).expect("fixture"),
        (OpenDecision::NothingToUse, None)
    );
    let (decision, delta) = view
        .open(corpse(7), observe(at(11, 11, 7), here, &[5, 6]))
        .expect("fixture");
    assert_eq!(decision, OpenDecision::Open);
    let delta = delta.expect("fixture");
    assert_eq!((delta.domain_id, delta.from, delta.to), (11, 1, 2));
    let shown = decode_open_container(&delta.payload).expect("fixture");
    // The corpse's handle names it; its entries get their own.
    let container = shown.container_handle.expect("fixture");
    assert_eq!(view.resolve(container), Some(corpse(7)));
    assert_eq!(shown.entries.len(), 2);
    assert_eq!(view.continuity().open_corpse, Some(corpse(7)));
}

#[test]
fn opening_another_corpse_closes_the_first() {
    let mut view = SessionItemView::resume(ItemViewContinuity::default());
    view.snapshot(inventory(&[]), None).expect("fixture");
    let here = at(10, 10, 7);
    let (_, first) = view
        .open(corpse(7), observe(here, here, &[5]))
        .expect("fixture");
    let first = decode_open_container(&first.expect("fixture").payload).expect("fixture");
    let (_, second) = view
        .open(corpse(8), observe(here, at(11, 10, 7), &[6]))
        .expect("fixture");
    let second = second.expect("fixture");
    assert_eq!((second.from, second.to), (2, 3));
    let shown = decode_open_container(&second.payload).expect("fixture");
    assert_eq!(
        view.resolve(shown.container_handle.expect("fixture")),
        Some(corpse(8))
    );
    // The first corpse and its entries left the view.
    assert_eq!(view.resolve(first.container_handle.expect("fixture")), None);
    assert_eq!(view.resolve(first.entries[0].handle), None);
    assert_eq!(view.continuity().open_corpse, Some(corpse(8)));
}

#[test]
fn every_closing_trigger_empties_domain_eleven() {
    let here = at(10, 10, 7);
    let triggers = [
        CloseTrigger::Moved { to: at(12, 10, 7) },
        CloseTrigger::Moved { to: at(10, 10, 6) },
        CloseTrigger::Teleported,
        CloseTrigger::Died,
        CloseTrigger::LoggedOut,
        CloseTrigger::ChannelTransfer,
        CloseTrigger::Decayed { corpse: corpse(7) },
    ];
    for trigger in triggers {
        let mut view = SessionItemView::resume(ItemViewContinuity::default());
        view.snapshot(inventory(&[]), None).expect("fixture");
        view.open(corpse(7), observe(here, here, &[5]))
            .expect("fixture");
        // A step in reach and another corpse decaying leave it open.
        assert_eq!(
            view.close(&CloseTrigger::Moved { to: at(11, 9, 7) })
                .expect("fixture"),
            None
        );
        assert_eq!(
            view.close(&CloseTrigger::Decayed { corpse: corpse(8) })
                .expect("fixture"),
            None
        );
        let delta = view.close(&trigger).expect("fixture").expect("closes");
        assert_eq!((delta.domain_id, delta.from, delta.to), (11, 2, 3));
        let shown = decode_open_container(&delta.payload).expect("fixture");
        assert_eq!(shown.container_handle, None);
        assert!(shown.entries.is_empty());
        assert_eq!(view.continuity().open_corpse, None);
        // Nothing left to close.
        assert_eq!(view.close(&trigger).expect("fixture"), None);
    }
}

#[test]
fn a_reconnect_reopens_the_corpse_only_while_it_is_in_reach() {
    let here = at(10, 10, 7);
    let mut first = SessionItemView::resume(ItemViewContinuity::default());
    first.snapshot(inventory(&[]), None).expect("fixture");
    first
        .open(corpse(7), observe(here, here, &[5]))
        .expect("fixture");
    let carried = first.continuity();
    assert_eq!(carried.open_corpse, Some(corpse(7)));

    let mut kept = SessionItemView::resume(carried);
    assert_eq!(kept.carried_open_corpse(), Some(corpse(7)));
    let [_, eleven] = kept
        .snapshot(inventory(&[]), Some(observe(at(11, 10, 7), here, &[5])))
        .expect("fixture");
    let shown = decode_open_container(&eleven.payload).expect("fixture");
    assert_eq!(
        kept.resolve(shown.container_handle.expect("fixture")),
        Some(corpse(7))
    );
    assert_eq!(kept.continuity().open_corpse, Some(corpse(7)));

    for reopen in [
        Some(observe(at(13, 10, 7), here, &[5])),
        Some(ItemTargetObservation {
            actor: here,
            target: UseItemTarget::Gone,
        }),
        None,
    ] {
        let mut dropped = SessionItemView::resume(carried);
        let [_, eleven] = dropped.snapshot(inventory(&[]), reopen).expect("fixture");
        let shown = decode_open_container(&eleven.payload).expect("fixture");
        assert_eq!(shown.container_handle, None);
        assert_eq!(dropped.continuity().open_corpse, None);
    }
    // A channel transfer closes it before the next snapshot.
    assert_eq!(carried.across_channel_transfer().open_corpse, None);
}

// The connection path: `serve_admitted` with capability 4 negotiated directly (it stays
// `offered: false` in production).
mod connection {
    use super::super::super::capabilities::{OfferedCapability, SelectedCapabilities};
    use super::super::super::connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, EarnedNotice, FirstEntryOutcome,
        FreshAdmissionAttempt, FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity,
        StepOutcome, UseCommand, UseOutcome, serve_admitted,
    };
    use super::super::super::world_spatial::{
        CAPABILITY_WORLD_SPATIAL_ENTITIES, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, EntityDetail,
        EntityKind, EntityRef, PLACEHOLDER_ACTOR_DIRECTION, PLACEHOLDER_APPEARANCE_REF,
        PLACEHOLDER_HEALTH_PERCENT, SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
        STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection, StepDisposition,
        WorldSpatialEntitiesDelta, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        WorldSpatialObservation, encode_step_intent, encode_step_result, encode_visibility_delta,
        encode_visibility_snapshot, encode_world_spatial,
    };
    use super::*;
    use crate::foundation::{
        ChannelId, CommandStatus, DomainSnapshot, ExactActorRef, GameSessionId, WorldId,
        encode_command_result, encode_single_chunk_snapshot, encode_state_delta,
    };
    use crate::gameplay_transport::container_view::ContainerObservation;
    use oteryn_protocol_oteryn::item_view::{
        CAPABILITY_ITEM_VIEW_MOVE_V1, CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
    };
    use oteryn_protocol_oteryn::world_object::{
        COMMAND_TYPE_USE_INTENT, SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
        STATE_DOMAIN_WORLD_OBJECT_OVERLAY, UseDisposition, WorldObjectTarget, encode_use_intent,
        encode_use_item_intent, encode_use_result,
    };
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::error::Error;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    type TestResult = Result<(), Box<dyn Error>>;

    const fn uuid_v7(tag: u8) -> [u8; 16] {
        let mut bytes = [tag; 16];
        bytes[6] = 0x70 | (tag & 0x0f);
        bytes[8] = 0x80 | (tag & 0x3f);
        bytes
    }

    const HERE: ActorPosition = at(10, 10, 7);
    const OFFERED: &[OfferedCapability] = &[
        OfferedCapability {
            id: CAPABILITY_WORLD_SPATIAL_ENTITIES,
            requires: &[],
        },
        OfferedCapability {
            id: CAPABILITY_ITEM_VIEW_MOVE_V1,
            requires: CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
        },
        OfferedCapability {
            id: oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
            requires: oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1_REQUIRES,
        },
        OfferedCapability {
            id: oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_TREE_V1,
            requires: oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_TREE_V1_REQUIRES,
        },
    ];

    fn item_view_selected() -> SelectedCapabilities {
        SelectedCapabilities::select(OFFERED, &[CAPABILITY_ITEM_VIEW_MOVE_V1, 6]).expect("select")
    }

    #[test]
    fn capability_4_is_selected_only_with_6() {
        assert_eq!(item_view_selected().as_slice(), [4, 6]);
        let alone =
            SelectedCapabilities::select(OFFERED, &[CAPABILITY_ITEM_VIEW_MOVE_V1]).expect("select");
        assert!(alone.as_slice().is_empty());
    }

    /// The Channel owner as the item view sees it: the backpack, one observation per item
    /// target read, a step and a world-object `USE` that may change the backpack.
    struct ViewAuthority {
        inventory: RefCell<Option<InventoryItems>>,
        inventory_reads: Cell<u32>,
        targets: RefCell<VecDeque<Option<ItemTargetObservation>>>,
        target_reads: RefCell<Vec<ItemKey>>,
        containers: RefCell<VecDeque<ContainerObservation>>,
        step_to: Option<ActorPosition>,
        after_use: Option<InventoryItems>,
    }

    impl ViewAuthority {
        fn new(inventory: Option<InventoryItems>) -> Self {
            Self {
                inventory: RefCell::new(inventory),
                inventory_reads: Cell::new(0),
                targets: RefCell::new(VecDeque::new()),
                target_reads: RefCell::new(Vec::new()),
                containers: RefCell::new(VecDeque::new()),
                step_to: None,
                after_use: None,
            }
        }

        fn targets(self, targets: Vec<Option<ItemTargetObservation>>) -> Self {
            *self.targets.borrow_mut() = targets.into();
            self
        }
    }

    #[test]
    fn dr710_external_container_handles_require_fresh_observation_after_despawn() -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                run(async {
                    use crate::gameplay_transport::connection::test_use_container_frame;
                    use crate::gameplay_transport::container_view::{ContainerViewState, refresh};
                    use crate::gameplay_transport::item_move::moved;
                    use crate::gameplay_transport::world_map::external_container_map;
                    use crate::gameplay_transport::world_spatial::VisibleKind;
                    use crate::gameplay_transport::world_spatial::{
                        ChannelEntity, SessionVisibility, WorldSpatialError,
                    };

                    for is_corpse in [true, false] {
                        let authority = ViewAuthority::new(Some(InventoryItems::default()));
                        let mut admitted = session(selected(ItemViewContinuity::default()))?;
                        if !is_corpse {
                            admitted.continuity.selected_capabilities =
                                SelectedCapabilities::select(OFFERED, &[4, 6, 12, 14])
                                    .ok_or("fixture capabilities")?;
                        }
                        let actor = admitted.runtime_actor.ok_or("fixture actor")?;
                        let mut channel = authority
                            .observe_visible_entities(actor)
                            .await
                            .ok_or("fixture visibility")?;
                        let mut visibility = SessionVisibility::with_objects(true);
                        let mut ground = external_container_map(HERE);
                        let key = |id| {
                            if is_corpse {
                                corpse(id)
                            } else {
                                instance(u16::from(id))
                            }
                        };
                        let mut disclose =
                            |id: Option<u8>, view: &mut SessionItemView| -> TestResult {
                                if is_corpse {
                                    let observer = channel.observer;
                                    channel
                                        .entities
                                        .retain(|entity| entity.identity == observer);
                                    if let Some(id) = id {
                                        channel.entities.push(ChannelEntity {
                                            identity: [id; ENTITY_IDENTITY_BYTES],
                                            kind: VisibleKind::Corpse {
                                                native_appearance_id: None,
                                                item_definition_ref: NonZeroU32::MIN,
                                            },
                                            ..channel.entities[0]
                                        });
                                    }
                                    visibility
                                        .refresh(&channel, &mut |entities| {
                                            view.attach_spatial_handles(entities)
                                                .map_err(|_| WorldSpatialError::LimitExceeded)
                                        })
                                        .map_err(|e| format!("{e:?}"))?;
                                } else {
                                    ground(
                                        id.and_then(|id| match key(id) {
                                            ItemKey::Instance(bytes) => Some(bytes),
                                            _ => None,
                                        }),
                                        view,
                                    );
                                }
                                Ok(())
                            };
                        let container = |entry| ContainerObservation::Container {
                            carried: true,
                            parent: None,
                            capacity: 20,
                            entries: vec![item(instance(entry))],
                        };
                        let new_view = |continuity| {
                            SessionItemView::resume(continuity)
                                .with_container_tree()
                                .with_map_view()
                        };
                        let mut before = new_view(ItemViewContinuity::default());
                        before
                            .snapshot(InventoryItems::default(), None)
                            .map_err(view_error)?;
                        before.views_snapshot().map_err(view_error)?;
                        disclose(Some(7), &mut before)?;
                        let old = before.table().handle(&key(7)).ok_or("original handle")?;
                        let mut views = (!is_corpse).then(ContainerViewState::default);
                        let mut items = Some(before);
                        if is_corpse {
                            authority.targets.borrow_mut().push_back(Some(observe(
                                HERE,
                                HERE,
                                &[5],
                            )));
                        } else {
                            authority.containers.borrow_mut().push_back(container(5));
                        }
                        assert!(matches!(
                            test_use_container_frame(
                                &authority,
                                &mut admitted,
                                &use_item(1, old)?,
                                &mut items,
                                &mut views
                            )
                            .await,
                            Some((OpenDecision::Open, Some(_)))
                        ));
                        let mut before = items.ok_or("opened item view")?;
                        let old_entry = before
                            .table()
                            .handle(&instance(5))
                            .ok_or("original entry handle")?;
                        // Remove the object from the owner observation. Refresh both its open view
                        // and the spatial/map projection that had advertised the root handle.
                        if let Some(views) = views.as_mut() {
                            authority
                                .containers
                                .borrow_mut()
                                .push_back(ContainerObservation::Gone);
                            assert!(
                                refresh::refresh(&authority, actor, None, views, &mut before)
                                    .await
                                    .map_err(view_error)?
                                    .is_some()
                            );
                            assert_eq!(views.open_views(), 0);
                        } else {
                            authority
                                .targets
                                .borrow_mut()
                                .push_back(Some(ItemTargetObservation {
                                    actor: HERE,
                                    target: UseItemTarget::Gone,
                                }));
                            let deltas = moved(
                                &authority,
                                actor,
                                UseCommand {
                                    game_session_id: admitted.game_session_id,
                                    command_id: 2,
                                    item_fence: None,
                                },
                                &mut before,
                            )
                            .await;
                            assert!(
                                deltas
                                    .iter()
                                    .any(|delta| delta.domain_id == STATE_DOMAIN_OPEN_CONTAINER)
                            );
                            assert_eq!(before.continuity().open_corpse, None);
                        }
                        disclose(None, &mut before)?;
                        assert_eq!(before.resolve(old), None);
                        assert_eq!(before.resolve(old_entry), None);

                        let mut after = new_view(before.continuity());
                        after
                            .snapshot(InventoryItems::default(), None)
                            .map_err(view_error)?;
                        after.views_snapshot().map_err(view_error)?;
                        assert_eq!(after.resolve(old), None);
                        assert!(after.table().handle(&key(8)).is_none());
                        disclose(Some(8), &mut after)?;
                        let fresh = after.table().handle(&key(8)).ok_or("replacement handle")?;
                        assert_ne!(old, fresh);
                        let mut items = Some(after);
                        if is_corpse {
                            authority.targets.borrow_mut().push_back(Some(observe(
                                HERE,
                                HERE,
                                &[6],
                            )));
                        } else {
                            authority.containers.borrow_mut().push_back(container(6));
                        }
                        assert!(matches!(
                            test_use_container_frame(
                                &authority,
                                &mut admitted,
                                &use_item(3, old)?,
                                &mut items,
                                &mut views
                            )
                            .await,
                            Some((OpenDecision::StaleState, None))
                        ));
                        assert!(matches!(
                            test_use_container_frame(
                                &authority,
                                &mut admitted,
                                &use_item(4, fresh)?,
                                &mut items,
                                &mut views
                            )
                            .await,
                            Some((OpenDecision::Open, Some(_)))
                        ));
                        assert_eq!(
                            *authority.target_reads.borrow(),
                            if is_corpse {
                                vec![key(7), key(7), key(8)]
                            } else {
                                vec![]
                            }
                        );
                        assert!(authority.containers.borrow().is_empty());
                    }
                    Ok(())
                })
                .map_err(|error| error.to_string())
            })?
            .join()
            .map_err(|_| "external container scenario panicked")?
            .map_err(Into::into)
    }

    fn view_error(error: ItemViewError) -> String {
        format!("{error:?}")
    }

    fn observation(position: ActorPosition) -> WorldSpatialObservation {
        WorldSpatialObservation {
            content_generation: [0x5c; 32],
            actor_position: position,
        }
    }

    impl FreshAdmissionAuthority for ViewAuthority {
        async fn admit(
            &self,
            _attempt: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        async fn observe(&self, _actor: ExactActorRef) -> Option<WorldSpatialObservation> {
            Some(observation(HERE))
        }

        async fn step(&self, _actor: ExactActorRef, _direction: StepDirection) -> StepOutcome {
            StepOutcome {
                disposition: StepDisposition::Moved,
                moved_to: self.step_to.map(observation),
            }
        }

        async fn use_object(
            &self,
            _actor: ExactActorRef,
            _use: UseCommand,
            _target: WorldObjectTarget,
        ) -> UseOutcome {
            if let Some(after) = &self.after_use {
                *self.inventory.borrow_mut() = Some(after.clone());
            }
            UseOutcome {
                disposition: UseDisposition::Committed,
                committed: None,
                earned: EarnedNotice::NoneEarned,
                reward_granted: None,
                gate_message_id: None,
                potion_utterance: None,
                refusal_detail: None,
            }
        }

        async fn observe_character_inventory(
            &self,
            _actor: ExactActorRef,
            _game_session_id: GameSessionId,
        ) -> Option<InventoryItems> {
            self.inventory_reads.set(self.inventory_reads.get() + 1);
            self.inventory.borrow().clone()
        }

        async fn observe_container(
            &self,
            _actor: ExactActorRef,
            _fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
            _target: ItemKey,
        ) -> Option<ContainerObservation> {
            self.containers.borrow_mut().pop_front()
        }

        async fn observe_item_target(
            &self,
            _actor: ExactActorRef,
            target: ItemKey,
        ) -> Option<ItemTargetObservation> {
            self.target_reads.borrow_mut().push(target);
            self.targets.borrow_mut().pop_front().flatten()
        }
    }

    fn session(continuity: SessionContinuity) -> Result<AdmittedSession, Box<dyn Error>> {
        let world_id = WorldId::decode(&uuid_v7(0x33))?;
        let channel_id = ChannelId::decode(&uuid_v7(0x44))?;
        Ok(AdmittedSession {
            game_session_id: GameSessionId::decode(&uuid_v7(0x22))?,
            world_id,
            channel_id,
            runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity,
            item_fence: None,
        })
    }

    fn selected(item_view: ItemViewContinuity) -> SessionContinuity {
        SessionContinuity {
            selected_capabilities: item_view_selected(),
            item_view,
            ..SessionContinuity::FRESH
        }
    }

    fn command(id: u64, command_type: u32, payload: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
        Ok(encode_client_command(
            1,
            &ClientCommandValue {
                command_id: id,
                command_type,
                payload,
            },
        )?)
    }

    fn use_item(id: u64, handle: ItemHandle) -> Result<Vec<u8>, Box<dyn Error>> {
        command(id, COMMAND_TYPE_USE_INTENT, &encode_use_item_intent(handle))
    }

    fn use_result(sequence: u64, id: u64, disposition: UseDisposition) -> Vec<u8> {
        encode_command_result(
            1,
            sequence,
            id,
            CommandStatus::Accepted,
            &encode_use_result(disposition).unwrap_or_default(),
        )
        .expect("result")
    }

    fn delta_frame(sequence: u64, delta: &ItemViewDelta) -> Vec<u8> {
        encode_state_delta(
            1,
            sequence,
            delta.domain_id,
            delta.from,
            delta.to,
            delta.delta_type,
            &delta.payload,
        )
        .expect("delta")
    }

    async fn serve(
        authority: &ViewAuthority,
        admitted: AdmittedSession,
        frames: &[Vec<u8>],
    ) -> Result<(ConnectionEnd, Vec<Vec<u8>>), Box<dyn Error>> {
        let (mut server, mut client): (DuplexStream, DuplexStream) = tokio::io::duplex(1 << 20);
        for frame in frames {
            let mut framed = (frame.len() as u32).to_be_bytes().to_vec();
            framed.extend_from_slice(frame);
            client.write_all(&framed).await?;
        }
        client.shutdown().await?;
        let end = serve_admitted(&mut server, admitted, authority, IDLE_LIVENESS).await;
        drop(server);
        let mut output = Vec::new();
        client.read_to_end(&mut output).await?;
        let mut frames = Vec::new();
        let mut cursor = 0;
        while cursor < output.len() {
            let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
            frames.push(output[cursor + 4..cursor + 4 + length].to_vec());
            cursor += 4 + length;
        }
        Ok((end, frames))
    }

    fn run(test: impl std::future::Future<Output = TestResult>) -> TestResult {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?
            .block_on(test)
    }

    fn ended(end: ConnectionEnd) -> Result<SessionContinuity, Box<dyn Error>> {
        match end {
            ConnectionEnd::AdmittedThenDisconnected(admitted) => Ok(admitted.continuity),
            other => Err(format!("unexpected end {other:?}").into()),
        }
    }

    /// VIS-3: the session's own actor, the only entity the fixture's Channel shows.
    fn own_actor(position: ActorPosition) -> WorldSpatialEntity {
        let world_id = WorldId::decode(&uuid_v7(0x33)).expect("world");
        let channel_id = ChannelId::decode(&uuid_v7(0x44)).expect("channel");
        WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity: ExactActorRef::transport_fixture(world_id, channel_id)
                    .placement_identity(),
                generation: ExactActorRef::transport_fixture(world_id, channel_id)
                    .actor_local_generation(),
            },
            position,
            detail: EntityDetail::Actor {
                direction: PLACEHOLDER_ACTOR_DIRECTION,
                appearance_ref: PLACEHOLDER_APPEARANCE_REF,
                health_percent: PLACEHOLDER_HEALTH_PERCENT,
            },
        }
    }

    /// The join snapshot the connection must send: domain 1, the empty overlay, then 9 and 11
    /// from `mirror`. With
    /// capability 4 (and so 6) domain 1 is the entity revision (VIS-3).
    fn snapshot(item_domains: Option<&[ItemViewSnapshotDomain; 2]>) -> Vec<Vec<u8>> {
        let (snapshot_type, spatial) = if item_domains.is_some() {
            let own = own_actor(HERE);
            encode_visibility_snapshot(
                item_view_selected().as_slice(),
                &WorldSpatialEntitiesSnapshot {
                    content_generation: observation(HERE).content_generation,
                    actor_position: HERE,
                    own_identity: own.entity.identity,
                    entities: vec![own],
                },
            )
            .expect("spatial")
        } else {
            (
                SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                encode_world_spatial(&observation(HERE)),
            )
        };
        let mut domains = vec![DomainSnapshot {
            domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            revision: 1,
            snapshot_type,
            payload: &spatial,
        }];
        domains.push(DomainSnapshot {
            domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            revision: 0,
            snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
            payload: &[],
        });
        for domain in item_domains.into_iter().flatten() {
            domains.push(DomainSnapshot {
                domain_id: domain.domain_id,
                revision: domain.revision,
                snapshot_type: domain.snapshot_type,
                payload: &domain.payload,
            });
        }
        encode_single_chunk_snapshot(1, 1, 0, &domains)
            .expect("snapshot")
            .into()
    }

    #[test]
    fn the_snapshot_carries_domains_9_and_11_only_with_capability_4() -> TestResult {
        run(async {
            // Without capability 4 the backpack is never read.
            let authority = ViewAuthority::new(Some(inventory(&[1, 2])));
            let (_, frames) = serve(&authority, session(SessionContinuity::FRESH)?, &[]).await?;
            assert_eq!(frames, snapshot(None));
            assert_eq!(authority.inventory_reads.get(), 0);

            let (end, frames) = serve(
                &authority,
                session(selected(ItemViewContinuity::default()))?,
                &[],
            )
            .await?;
            let mut mirror = SessionItemView::resume(ItemViewContinuity::default());
            let domains = mirror.snapshot(inventory(&[1, 2]), None).expect("snapshot");
            assert_eq!(frames, snapshot(Some(&domains)));
            assert_eq!(ended(end)?.item_view, mirror.continuity());
            assert_eq!(mirror.continuity().handle_counter, 3);

            // An unreadable backpack fails closed before any snapshot: only
            // SESSION_JOIN_UNAVAILABLE is sent.
            let authority = ViewAuthority::new(None);
            let admitted = session(selected(ItemViewContinuity::default()))?;
            let (end, frames) = serve(&authority, admitted, &[]).await?;
            assert_eq!(
                frames,
                [oteryn_protocol_oteryn::encode_protocol_error(
                    oteryn_protocol_oteryn::FoundationProtocolError::SessionJoinUnavailable,
                    admitted.continuity.connection_generation,
                )
                .expect("error frame")]
            );
            assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
            Ok(())
        })
    }

    #[test]
    fn use_with_an_item_target_maps_every_disposition_and_writes_nothing() -> TestResult {
        run(async {
            let carried = ItemViewContinuity {
                handle_counter: 40,
                inventory_revision: 3,
                container_revision: 2,
                open_corpse: Some(corpse(7)),
                ..ItemViewContinuity::default()
            };
            let near = observe(HERE, at(11, 10, 7), &[5]);
            let far = observe(at(13, 10, 7), at(11, 10, 7), &[5]);
            let other = ItemTargetObservation {
                actor: HERE,
                target: UseItemTarget::NotACorpse,
            };
            let mut mirror = SessionItemView::resume(carried);
            let domains = mirror
                .snapshot(inventory(&[1]), Some(near.clone()))
                .expect("snapshot");
            let container = decode_open_container(&domains[1].payload)
                .expect("decode")
                .container_handle
                .expect("reopened");
            let backpack = mirror.table().handle(&instance(0)).expect("backpack");
            assert!(container.get() > 40 && backpack.get() > 40);

            let authority = ViewAuthority::new(Some(inventory(&[1]))).targets(vec![
                Some(near.clone()),
                Some(near.clone()),
                Some(far),
                Some(other),
                None,
            ]);
            let (end, frames) = serve(
                &authority,
                session(selected(carried))?,
                &[
                    // A handle from before this snapshot is stale without any read.
                    use_item(1, handle(40))?,
                    use_item(2, container)?,
                    use_item(3, container)?,
                    use_item(4, backpack)?,
                    use_item(5, backpack)?,
                ],
            )
            .await?;
            let (_, opened) = mirror.open(corpse(7), near).expect("open");
            let opened = opened.expect("opened");
            let mut expected = snapshot(Some(&domains));
            expected.extend([
                use_result(1, 1, UseDisposition::StaleState),
                use_result(2, 2, UseDisposition::Committed),
                delta_frame(3, &opened),
                use_result(4, 3, UseDisposition::TooFar),
                use_result(5, 4, UseDisposition::NothingToUse),
                use_result(6, 5, UseDisposition::StaleState),
            ]);
            assert_eq!(frames, expected);
            assert_eq!(
                *authority.target_reads.borrow(),
                [corpse(7), corpse(7), corpse(7), instance(0), instance(0)]
            );
            // The serve loop binds every decoded plain USE of a backpack item before
            // dispatch (legacy replay binding, whatever the disposition): the last is 5.
            mirror.remember_plain_use(4, backpack);
            mirror.remember_plain_use(5, backpack);
            let ended = ended(end)?;
            assert_eq!(ended.item_view, mirror.continuity());
            assert_eq!(ended.item_view.container_revision, 4);
            Ok(())
        })
    }

    #[test]
    fn resume_snapshot_closes_the_carried_corpse_when_the_read_is_unavailable() -> TestResult {
        run(async {
            let carried = ItemViewContinuity {
                open_corpse: Some(corpse(7)),
                ..ItemViewContinuity::default()
            };
            let mut mirror = SessionItemView::resume(carried);
            let domains = mirror
                .snapshot(inventory(&[1]), None)
                .map_err(|_| "closed corpse snapshot")?;
            let authority = ViewAuthority::new(Some(inventory(&[1]))).targets(vec![None]);
            let (end, frames) = serve(&authority, session(selected(carried))?, &[]).await?;
            assert_eq!(frames, snapshot(Some(&domains)));
            assert_eq!(*authority.target_reads.borrow(), [corpse(7)]);
            assert_eq!(ended(end)?.item_view, mirror.continuity());
            assert_eq!(mirror.continuity().open_corpse, None);
            Ok(())
        })
    }

    #[test]
    fn a_step_out_of_reach_closes_the_open_corpse() -> TestResult {
        run(async {
            let carried = ItemViewContinuity {
                open_corpse: Some(corpse(7)),
                ..ItemViewContinuity::default()
            };
            let near = observe(HERE, at(11, 10, 7), &[5]);
            let mut authority =
                ViewAuthority::new(Some(inventory(&[]))).targets(vec![Some(near.clone())]);
            authority.step_to = Some(at(9, 10, 7));
            let (end, frames) = serve(
                &authority,
                session(selected(carried))?,
                &[command(
                    1,
                    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                    &encode_step_intent(StepDirection::West),
                )?],
            )
            .await?;
            let mut mirror = SessionItemView::resume(carried);
            let domains = mirror
                .snapshot(inventory(&[]), Some(near))
                .expect("snapshot");
            let closed = mirror
                .close(&CloseTrigger::Moved { to: at(9, 10, 7) })
                .expect("close")
                .expect("closed");
            let mut expected = snapshot(Some(&domains));
            expected.extend([
                encode_command_result(
                    1,
                    1,
                    1,
                    CommandStatus::Accepted,
                    &encode_step_result(StepDisposition::Moved),
                )?,
                {
                    let (delta_type, payload) = encode_visibility_delta(
                        item_view_selected().as_slice(),
                        &WorldSpatialEntitiesDelta {
                            content_generation: observation(HERE).content_generation,
                            actor_position: at(9, 10, 7),
                            enter: Vec::new(),
                            update: vec![own_actor(at(9, 10, 7))],
                            leave: Vec::new(),
                        },
                    )
                    .expect("spatial delta");
                    encode_state_delta(
                        1,
                        2,
                        STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                        1,
                        2,
                        delta_type,
                        &payload,
                    )?
                },
                delta_frame(3, &closed),
            ]);
            assert_eq!(frames, expected);
            assert_eq!(ended(end)?.item_view.open_corpse, None);
            Ok(())
        })
    }

    #[test]
    fn a_committed_use_sends_the_inventory_delta_only_when_the_backpack_changed() -> TestResult {
        run(async {
            let mut authority = ViewAuthority::new(Some(inventory(&[1])));
            authority.after_use = Some(inventory(&[2, 1]));
            let chest = encode_use_intent(&WorldObjectTarget {
                placement: vec![1, 2, 3],
                expected_revision: 0,
            })
            .expect("intent");
            let (_, frames) = serve(
                &authority,
                session(selected(ItemViewContinuity::default()))?,
                &[
                    command(1, COMMAND_TYPE_USE_INTENT, &chest)?,
                    command(2, COMMAND_TYPE_USE_INTENT, &chest)?,
                ],
            )
            .await?;
            let mut mirror = SessionItemView::resume(ItemViewContinuity::default());
            let domains = mirror.snapshot(inventory(&[1]), None).expect("snapshot");
            let changed = mirror
                .inventory_committed(inventory(&[2, 1]))
                .expect("commit")
                .expect("changed");
            let mut expected = snapshot(Some(&domains));
            expected.extend([
                use_result(1, 1, UseDisposition::Committed),
                delta_frame(2, &changed),
                use_result(3, 2, UseDisposition::Committed),
            ]);
            assert_eq!(frames, expected);
            Ok(())
        })
    }

    #[test]
    fn a_resumed_connection_reissues_handles_and_every_older_one_is_stale() -> TestResult {
        run(async {
            let other = ItemTargetObservation {
                actor: HERE,
                target: UseItemTarget::NotACorpse,
            };
            let authority = ViewAuthority::new(Some(inventory(&[1])))
                .targets(vec![Some(other.clone()), Some(other)]);
            let (end, _) = serve(
                &authority,
                session(selected(ItemViewContinuity::default()))?,
                &[use_item(1, handle(1))?],
            )
            .await?;
            let lost = ended(end)?;
            assert_eq!(lost.item_view.handle_counter, 2);
            // The resumed connection carries the counter and revisions; the old handle 1 no
            // longer names the backpack, so it is stale without any read.
            let resumed = SessionContinuity {
                connection_generation: 1,
                next_command_id: 1,
                server_sequence: 0,
                ..lost
            };
            let (end, frames) =
                serve(&authority, session(resumed)?, &[use_item(1, handle(1))?]).await?;
            let mut mirror = SessionItemView::resume(lost.item_view);
            let domains = mirror.snapshot(inventory(&[1]), None).expect("snapshot");
            assert!(domains[0].revision > lost.item_view.inventory_revision);
            let mut expected = snapshot(Some(&domains));
            expected.push(use_result(1, 1, UseDisposition::StaleState));
            assert_eq!(frames, expected);
            assert_eq!(authority.target_reads.borrow().len(), 1);
            assert_eq!(ended(end)?.item_view.handle_counter, 4);
            Ok(())
        })
    }
}

#[test]
fn inventory_snapshot_uses_the_world_map_appearance_binding() {
    for (key, appearance) in [
        ("oteryn:item.tibia.i2854", 2854),
        ("donor:crystalserver@201189f:item/28827", 28827),
        ("oteryn:item.no-appearance", 0),
    ] {
        let backpack = CharacterBackpack {
            backpack: InventoryItem {
                item_instance_id: [1; 16],
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.into(),
                    revision_ref: "r1".into(),
                },
                quantity: 1,
            },
            entries: vec![],
            fluids: Default::default(),
        };
        // A generation-specific compact reference deliberately differs from the appearance.
        let inventory = inventory_from_backpack(Some(&backpack), |_| NonZeroU32::new(17))
            .expect("indexed backpack");
        let mut session = SessionItemView::resume(ItemViewContinuity::default()).with_appearances();
        let [inventory, _] = session.snapshot(inventory, None).expect("snapshot");
        let item = oteryn_protocol_oteryn::item_view::decode_character_inventory_with_appearances(
            &inventory.payload,
            false,
            true,
        )
        .expect("wire inventory")
        .main_backpack
        .expect("backpack");
        assert_eq!(item.item_definition_ref.get(), 17);
        assert_eq!(
            item.appearance_id,
            crate::map::view::appearance_id(
                key,
                crate::map::palette_appearance(key).map(u32::from)
            )
        );
        assert_eq!(item.appearance_id, appearance);
    }
}

#[test]
fn a_forty_eight_entry_corpse_is_shown_whole_only_with_capability_512() {
    use oteryn_protocol_oteryn::item_view::{
        MAX_CORPSE_CONTAINER_48_ENTRIES, MAX_OPEN_CONTAINER_ENTRIES, decode_open_container_for,
    };
    let here = at(10, 10, 7);
    let contents: Vec<u16> = (100..148).collect();
    assert_eq!(contents.len(), MAX_CORPSE_CONTAINER_48_ENTRIES);

    // CORPSE48: a 514 session sees and may take every entry.
    let mut view =
        SessionItemView::resume(ItemViewContinuity::default()).with_corpse_container_48();
    view.snapshot(inventory(&[]), None).expect("fixture");
    let (decision, delta) = view
        .open(corpse(7), observe(here, here, &contents))
        .expect("48 entries");
    assert_eq!(decision, OpenDecision::Open);
    let shown =
        decode_open_container_for(&delta.expect("delta").payload, false, true).expect("514 view");
    assert_eq!(shown.entries.len(), 48);
    assert_eq!(view.open_corpse_of(&instance(147)), Some(corpse(7)));
    assert_eq!(view.table().limit(), MAX_LIVE_ITEM_HANDLES + 18);

    // A legacy session never receives more than 30 and cannot take a hidden entry.
    let mut legacy = SessionItemView::resume(ItemViewContinuity::default());
    legacy.snapshot(inventory(&[]), None).expect("fixture");
    let (decision, delta) = legacy
        .open(corpse(7), observe(here, here, &contents))
        .expect("legacy view");
    assert_eq!(decision, OpenDecision::Open);
    let shown = decode_open_container(&delta.expect("delta").payload).expect("legacy view");
    assert_eq!(shown.entries.len(), MAX_OPEN_CONTAINER_ENTRIES);
    assert_eq!(legacy.open_corpse_of(&instance(129)), Some(corpse(7)));
    assert_eq!(legacy.open_corpse_of(&instance(130)), None);
    assert_eq!(legacy.table().limit(), MAX_LIVE_ITEM_HANDLES);
    // The same 48 entries observed again produce no delta.
    assert_eq!(
        legacy
            .open_corpse_committed(Some(observe(here, here, &contents)))
            .expect("unchanged"),
        None
    );
    // Taking the first entry reveals the 31st.
    let delta = legacy
        .open_corpse_committed(Some(observe(here, here, &contents[1..])))
        .expect("changed")
        .expect("delta");
    let shown = decode_open_container(&delta.payload).expect("legacy view");
    assert_eq!(shown.entries.len(), MAX_OPEN_CONTAINER_ENTRIES);
    assert_eq!(legacy.open_corpse_of(&instance(130)), Some(corpse(7)));
}

/// Crystal data/events/scripts/player.lua:268-280: the second amulet waits 2000 ms.
#[tokio::test(start_paused = true)]
async fn a_second_stone_skin_amulet_waits_two_seconds() {
    let amulet = |n| ViewItem {
        appearance_id: 3081,
        ..item(instance(n))
    };
    let mut view = SessionItemView::resume(ItemViewContinuity::default());
    view.snapshot(
        InventoryItems {
            main_backpack: Some(item(instance(0))),
            entries: vec![amulet(1), amulet(2), item(instance(3))],
            equipment: Vec::new(),
        },
        None,
    )
    .expect("fixture");
    let start = Instant::now();
    let after = |ms| start + std::time::Duration::from_millis(ms);
    assert!(view.admit_necklace(1, &instance(1), start));
    assert!(view.admit_necklace(1, &instance(1), after(5)), "sent again");
    assert!(!view.admit_necklace(2, &instance(2), after(1_999)));
    assert!(
        view.admit_necklace(3, &instance(3), after(1_999)),
        "no amulet"
    );
    assert!(view.admit_necklace(4, &instance(2), after(2_000)));
    assert!(!view.admit_necklace(5, &instance(1), after(3_999)));
}
