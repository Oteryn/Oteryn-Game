#![allow(clippy::expect_used)]
use super::*;

#[test]
fn w19_house_base_facts_exclude_channel_door_rotation_and_callback_overrides() {
    let pos = TilePos {
        x: 6,
        y: 0,
        floor: -7,
    };
    let key = placement_key(pos, 0).expect("placement");
    let before = EntryFacts {
        definition: MapDefinition::Item(NonZeroU32::MIN),
        terrain_kind: None,
        appearance_id: 2358,
        blocks_projectile: false,
        pickupable: false,
        bound: false,
        count: 1,
        sub_type: 0,
    };
    let mut facts = BundleFacts::default();
    std::sync::Arc::make_mut(&mut facts.palette).push(PaletteFacts {
        static_surface: false,
        family: Family::Item,
        id: 17,
        facts: before,
        ground_speed: None,
        solid: false,
        door: PaletteDoor::No,
        door_predicates: DoorPredicates::default(),
    });
    std::sync::Arc::make_mut(&mut facts.placements).push((
        key,
        Placement {
            palette: 0,
            bound: false,
            fixed_reward: false,
            dropped: false,
            count: 1,
            sub_type: 0,
            attrs: Attrs::default(),
            pickup: Err(pickup::Ineligible::NotPickupable),
        },
    ));
    let opened = EntryFacts {
        appearance_id: 2359,
        ..before
    };
    facts
        .doors
        .push(key, true, false, opened, false, None, None, None);
    facts.doors.finish();
    assert_eq!(
        facts.doors.toggle(key, 0, false, 1, true),
        Some(door::DoorUse::Toggled {
            revision: 1,
            open: true
        })
    );
    assert_eq!(facts.pinned().base_entry(pos, 0, 17), Some(opened));
    assert_eq!(facts.pinned().object_revision(key), 1);
    let check_base = |facts: &BundleFacts| {
        let base = facts.base_only();
        assert_eq!(base.base_entry(pos, 0, 17), Some(before));
        assert!(!base.base_hidden(key));
        assert_eq!(base.object_revision(key), 0);
    };
    check_base(&facts);
    let rotated = EntryFacts {
        appearance_id: 2360,
        ..before
    };
    Arc::make_mut(&mut facts.rotations.lock().expect("rotations")).insert(key, (2, rotated));
    assert_eq!(facts.pinned().base_entry(pos, 0, 17), Some(rotated));
    assert_eq!(facts.pinned().object_revision(key), 2);
    check_base(&facts);
    let changed = EntryFacts {
        appearance_id: 2361,
        ..before
    };
    {
        let mut callbacks = facts.callbacks.lock().expect("callbacks");
        let callbacks = Arc::make_mut(&mut callbacks);
        callbacks.changed.insert(key, (3, changed));
        callbacks.hidden.insert(key);
    }
    assert_eq!(facts.pinned().base_entry(pos, 0, 17), Some(changed));
    assert!(facts.pinned().base_hidden(key));
    assert_eq!(facts.pinned().object_revision(key), 3);
    check_base(&facts);
}

/// A step teleport publishes a revision of the ground it stands on without changing it
/// (Crystal movements_teleports.lua:1-50, the lookout of the sea serpent hunt on item 470).
#[test]
fn an_item_ground_keeps_its_speed_after_a_callback_revision() {
    let item = |_: &str| {
        Some(ItemDefinition {
            reference: NonZeroU32::MIN,
            solid: Some(false),
            blocks_projectile: false,
            pickupable: false,
            door: false,
        })
    };
    let speed = |key: &str| {
        let entry = PaletteEntry {
            key: key.into(),
            family: Family::Item,
            id: 0,
            terrain: None,
        };
        let palette = palette_facts(&entry, &item).expect("palette facts");
        let key = placement_key(
            TilePos {
                x: 6,
                y: 0,
                floor: -2,
            },
            0,
        )
        .expect("placement");
        let mut facts = BundleFacts::default();
        std::sync::Arc::make_mut(&mut facts.palette).push(palette);
        let mut callbacks = CallbackStates::default();
        callbacks.changed.insert(key, (1, palette.facts));
        facts.projected_ground_speed(&callbacks, key, (true, 95), None)
    };
    assert_eq!(speed("oteryn:item.tibia.i470"), 95);
    // An Item that is no ground still leaves the tile without one.
    assert_eq!(
        speed("oteryn:item.tibia.i4408"),
        view::effective_ground_speed(true, 0)
    );
}
