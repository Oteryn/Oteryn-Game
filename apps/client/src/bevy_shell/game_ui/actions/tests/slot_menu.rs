//! The entries of the slot menu and the window each of them opens.
use super::player_assignment::{POTION, carry, show_bar, spells};
use super::*;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, player_keys::button_captioned, scenario,
    },
    play::BarAction,
};

#[test]
fn slot_menu_lists_tibia_entries_and_the_bar_lock_state() {
    let labels = |locked, filled| {
        menu_items(locked, filled)
            .into_iter()
            .map(|(item, _)| match item {
                popup::Item::Entry { label, checked, .. } => {
                    format!(
                        "{label}{}",
                        checked.map_or("", |on| if on { " [x]" } else { " [ ]" })
                    )
                }
                popup::Item::Separator => "-".to_owned(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels(
            true,
            Filled {
                action: Some(MenuChoice::AssignObject),
                hotkey: true,
            }
        ),
        [
            "Assign Spell",
            "Edit Object",
            "Assign Text",
            "Assign Passive Ability",
            "Assign Action",
            "Edit Hotkey",
            "Assign Multi-Action",
            "-",
            "Clear Action",
            "-",
            "Lock Action Bar [x]",
            "Hide Action Bar",
            "-",
            "Reset Zoom",
        ]
    );
    // An empty slot has nothing to edit or clear.
    let empty = labels(false, Filled::default());
    assert_eq!(empty[5], "Assign Hotkey");
    assert!(!empty.contains(&"Clear Action".to_owned()));
    assert_eq!(empty[8], "Lock Action Bar [ ]");
}

/// The physical centre of the carried potion.
fn potion(app: &mut App) -> Option<Vec2> {
    let world = app.world_mut();
    world
        .query::<(
            &super::super::super::ItemDragSource,
            &bevy::ui::UiGlobalTransform,
        )>()
        .iter(world)
        .find(|(source, _)| source.item.handle.get() == POTION)
        .map(|(_, at)| at.translation)
}

fn choose(client: &mut Client, caption: &'static str) -> TestResult {
    client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
    client.click(caption, |app| button_captioned(app, caption))
}

fn picks(app: &mut App) -> usize {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<pick::Pick>>()
        .iter(world)
        .count()
}

/// OTClient's `assignItemEvent`: the next click names the item, and the bag stays usable after.
#[test]
fn assign_object_takes_the_item_of_the_next_click() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            show_bar(owner)?;
            // The battle list would share the sidebar's height with the container.
            owner
                .settings
                .preferences
                .visible_panels
                .retain(|panel| panel != "battle");
            carry(outbox)
        })?;
        client.drain();
        choose(&mut client, "Assign Object")?;
        assert!(
            !client
                .app
                .world()
                .resource::<editor::EditorState>()
                .active()
        );
        assert_eq!(picks(&mut client.app), 1);

        // A click beside every item assigns nothing.
        let empty = client.tile_pixel(oteryn_renderer::TileCoord::new(100, 99))?;
        client.player_click_at(empty)?;
        client.wait("the end of the pick", |app| picks(app) == 0)?;
        assert!(
            !client
                .app
                .world()
                .resource::<editor::EditorState>()
                .active()
        );
        while let Ok(command) = client.commands.try_recv() {
            assert!(
                !matches!(
                    command,
                    crate::combat_input::PlayCommand::WorldContext(_)
                        | crate::combat_input::PlayCommand::Combat(_)
                ),
                "the pick click sent {command:?}"
            );
        }

        choose(&mut client, "Assign Object")?;
        let at = potion(&mut client.app).ok_or("the potion")?;
        client.player_click_at(at)?;
        client.wait("the object window", |app| {
            app.world().resource::<editor::EditorState>().active()
        })?;
        assert!(button_captioned(&mut client.app, "Send text").is_none());
        client.option_press("Use on self", |app| button_captioned(app, "Use on self"))?;
        client.option_press("Close", |app| button_captioned(app, "Close"))?;
        let saved = client.link()?.slot_snapshot(1).and_then(|slot| slot.action);
        assert!(
            matches!(&saved, Some(BarAction::Use { definition, mode, .. })
                if definition.get() == 43 && *mode == crate::play::ItemUseMode::SelfActor),
            "{saved:?}"
        );
        // The filled slot opens its window at once.
        choose(&mut client, "Edit Object")?;
        client.wait("the object window", |app| {
            app.world().resource::<editor::EditorState>().active()
        })?;
        Ok(())
    })
}

#[test]
fn each_entry_opens_its_own_window_and_clear_action_empties_the_slot() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            show_bar(owner)?;
            spells(outbox)
        })?;
        client.drain();
        for (entry, own, other) in [
            ("Assign Spell", "Haste", "Instinct"),
            ("Assign Text", "Send text", "Haste"),
            ("Assign Passive Ability", "Instinct", "Send text"),
            ("Assign Multi-Action", "Multiaction", "Send text"),
        ] {
            choose(&mut client, entry)?;
            client.wait(own, |app| button_captioned(app, own).is_some())?;
            assert!(
                button_captioned(&mut client.app, other).is_none(),
                "{entry} shows {other}"
            );
            client.option_press("Close", |app| button_captioned(app, "Close"))?;
            client.wait("the closed window", |app| {
                !app.world().resource::<editor::EditorState>().active()
            })?;
        }
        client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
        assert!(button_captioned(&mut client.app, "Clear Action").is_none());
        client.click("Assign Multi-Action", |app| {
            button_captioned(app, "Assign Multi-Action")
        })?;
        client.option_press("Haste", |app| button_captioned(app, "Haste"))?;
        client.option_press("Multiaction", |app| button_captioned(app, "Multiaction"))?;
        client.wait("the closed window", |app| {
            !app.world().resource::<editor::EditorState>().active()
        })?;
        client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
        client.wait("the edit entry", |app| {
            button_captioned(app, "Edit Multi-Action").is_some()
        })?;
        client.click("Clear Action", |app| button_captioned(app, "Clear Action"))?;
        let saved = client.link()?.slot_snapshot(1).and_then(|slot| slot.action);
        assert_eq!(saved, None);
        Ok(())
    })
}
