//! The shrine window with and without the player's own pictures.
use super::*;
use crate::bevy_shell::{
    game_ui::parts::probe::{cell, cells, install},
    local_art::{Art, tests::write},
};

const IMBUEMENTS: Art = Art::new("images/imbuing/imbuement-icons.png", 5248, 64);
const EMPTY: Art = Art::new("images/imbuing/imbuing-slot-empty.png", 64, 64);
const IMBUE: [Art; 2] = [
    Art::new("images/imbuing/imbuing-icon-imbue-active.png", 61, 60),
    Art::new("images/imbuing/imbuing-icon-imbue-disabled.png", 61, 60),
];
const ALL: [Art; 4] = [IMBUEMENTS, EMPTY, IMBUE[0], IMBUE[1]];

/// A window with Scorch of the second tier on its only occupied slot, and without an offer.
fn window(folder: &std::path::Path) -> App {
    let mut shown = panel();
    if let Some(window) = &mut shown.window {
        window.slot_count = 2;
        window.offers.clear();
        window.applied.truncate(1);
        for applied in &mut window.applied {
            applied.slot = 0;
            applied.family = 21;
            applied.tier = 2;
        }
    }
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_resource(ShrineWidgetFixture {
            panel: shown,
            items: Vec::new(),
            selection: Selection::default(),
        })
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, render_shrine_widget).chain(),
        );
    install(&mut app, folder);
    app.update();
    app
}

#[test]
fn slots_and_actions_show_the_pictures_of_their_state() -> TestResult {
    let folder = tempfile::tempdir()?;
    for art in ALL {
        write(folder.path(), art)?;
    }
    let mut app = window(folder.path());
    assert_eq!(cells(&mut app, IMBUEMENTS), [cell(14, 64)]);
    assert_eq!(cells(&mut app, EMPTY).len(), 1);
    assert!(cells(&mut app, IMBUE[0]).is_empty());
    assert_eq!(cells(&mut app, IMBUE[1]).len(), 1);
    // The slots are tiles beside each other.
    let world = app.world_mut();
    let slots: Vec<_> = world
        .query::<(&Control, &Node, &ChildOf)>()
        .iter(world)
        .filter(|(control, ..)| matches!(control.kind, Kind::Slot(_)))
        .map(|(_, node, list)| ((node.width, node.height), list.parent()))
        .collect();
    assert_eq!(slots.len(), 2);
    for (size, list) in slots {
        assert_eq!(size, (px(66.), px(66.)));
        let list = world.get::<Node>(list).ok_or("the list")?;
        assert_eq!(list.flex_direction, FlexDirection::Row);
    }
    Ok(())
}

#[test]
fn without_the_folder_the_actions_keep_their_words() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut app = window(folder.path());
    for art in ALL {
        assert!(cells(&mut app, art).is_empty());
    }
    let world = app.world_mut();
    let imbue = world
        .query::<(&Control, &Node)>()
        .iter(world)
        .find(|(control, _)| matches!(control.kind, Kind::Apply))
        .map(|(_, node)| (node.width, node.min_height));
    assert_eq!(imbue, Some((px(128.), px(66.))));
    Ok(())
}
