//! Every equipment slot stands where the reference client has it: the weapon left, the shield right.
use super::*;
use bevy::asset::AssetPlugin;
use oteryn_client_ui::equipment::{EquipmentSlot as E, EquippedItem};

#[test]
fn every_equipment_slot_stands_on_its_side_of_the_screen() -> TestResult {
    check(true)?;
    check(false)
}

fn check(armed: bool) -> TestResult {
    let (weapon, shield) = (entry(21, 1)?, entry(22, 1)?);
    let (link, _commands, outbox) = play_channel();
    PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: None,
            entries: vec![],
            equipment: [(E::RightHand, weapon), (E::LeftHand, shield)]
                .into_iter()
                .filter(|_| armed)
                .map(|(slot, item)| EquippedItem { slot, item })
                .collect(),
        }),
        Some(Default::default()),
        true,
        true,
    );
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<ButtonInput<MouseButton>>()
    .init_resource::<super::super::super::shared::EquipmentWidget>()
    .insert_non_send(host(link)?)
    .add_systems(
        Startup,
        (
            super::super::super::super::ui::setup,
            super::super::super::setup,
        )
            .chain(),
    );
    install(&mut app);
    app.update();
    let mut roots = app
        .world_mut()
        .query_filtered::<&mut Node, With<super::super::super::GameRoot>>();
    for mut root in roots.iter_mut(app.world_mut()) {
        root.display = Display::Flex;
    }
    app.update();
    let row = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find(|(_, name)| name.as_str() == "equipment.row")
        .map(|(entity, _)| entity)
        .ok_or("row")?;
    let world = app.world();
    let below = |entity: Entity| {
        let mut found = Vec::new();
        let mut open = vec![entity];
        while let Some(entity) = open.pop() {
            found.push(entity);
            if let Some(children) = world.get::<Children>(entity) {
                open.extend(children.iter());
            }
        }
        found
    };
    // Left to right, each column top to bottom.
    let columns: Vec<Vec<_>> = world
        .get::<Children>(row)
        .ok_or("columns")?
        .iter()
        .map(|column| {
            world
                .get::<Children>(column)
                .into_iter()
                .flat_map(|cells| cells.iter())
                .filter_map(|cell| Some((cell, world.get::<Slot>(cell)?)))
                .collect()
        })
        .collect();
    let places: Vec<Vec<_>> = columns
        .iter()
        .map(|column| column.iter().map(|(_, slot)| slot.location).collect())
        .collect();
    let on = Location::Equipment;
    assert_eq!(
        places,
        [
            vec![on(E::Necklace), on(E::RightHand), on(E::Ring)],
            vec![on(E::Head), on(E::Armor), on(E::Legs), on(E::Feet)],
            vec![Location::Inventory, on(E::LeftHand), on(E::Ammo)],
        ]
    );
    for (column, item) in [(0, weapon), (2, shield)] {
        assert_eq!(
            columns[column][1].1.item,
            armed.then_some(item),
            "column {column}"
        );
    }
    if armed {
        return Ok(());
    }
    // The picture of each empty slot; the hand pictures are named by the side of the screen.
    let pictures = [
        vec!["slot-necklace", "slot-left-hand", "slot-ring"],
        vec!["slot-head", "slot-armor", "slot-legs", "slot-feet"],
        vec!["slot-backpack", "slot-right-hand", "slot-ammo"],
    ];
    for (cells, keys) in columns.iter().zip(pictures) {
        for ((cell, _), key) in cells.iter().zip(keys) {
            assert!(
                below(*cell).into_iter().any(|entity| world
                    .get::<super::super::super::art::ArtSlot>(entity)
                    .is_some_and(|art| art.key == key)),
                "{key}"
            );
        }
    }
    Ok(())
}
