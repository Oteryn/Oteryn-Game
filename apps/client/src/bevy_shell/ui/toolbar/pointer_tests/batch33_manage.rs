//! The window of the button row under a real pointer: hide, move and defaults, over restarts.
use super::*;
use crate::{bevy_shell::click_harness::player_keys::button_captioned, play::SettingsState};
use bevy::ui::UiGlobalTransform;
use std::path::Path;

fn started(path: &Path) -> TestResult<Client> {
    Client::new(SIZES[1], |owner, _| {
        owner.settings = SettingsState::new(Some(path.into()));
        Ok(())
    })
}

/// The buttons beside the game in the order in which the player reads them.
fn row(client: &mut Client) -> TestResult<Vec<&'static str>> {
    for _ in 0..3 {
        client.app.update();
    }
    let mut shown = Vec::new();
    for (_, id, _) in super::super::grid::entries() {
        let entity = find(&mut client.app, id).ok_or(id)?;
        let world = client.app.world();
        let node = world.get::<Node>(entity).ok_or("node")?;
        if node.display != Display::None {
            let at = world.get::<UiGlobalTransform>(entity).ok_or("place")?;
            let at = at.translation.round().as_ivec2();
            shown.push(((at.y, at.x), id));
        }
    }
    shown.sort_unstable();
    Ok(shown.into_iter().map(|(_, id)| id).collect())
}

/// The button with this caption in the window's row of the entry.
fn beside(app: &mut App, entry: &str, caption: &str) -> Option<Entity> {
    let toggle = button_captioned(app, entry)?;
    let world = app.world();
    let row = world.get::<ChildOf>(toggle)?.parent();
    world.get::<Children>(row)?.iter().find(|button| {
        world.get::<Children>(*button).is_some_and(|texts| {
            texts.iter().any(|text| {
                world
                    .get::<Text>(text)
                    .is_some_and(|text| text.0 == caption)
            })
        })
    })
}

fn saved(client: &mut Client) -> TestResult {
    client.wait("the settings saved", |app| {
        let settings = &app.world().non_send::<HostOwner>().settings;
        !settings.preference_save_pending()
    })
}

#[test]
fn a_hidden_and_a_moved_button_and_the_defaults_stay_after_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let mut client = started(&path)?;
        assert_eq!(row(&mut client)?, DEFAULT);

        client.click("Manage", |app| find(app, MANAGE))?;
        client.click_scrolled("the box of the VIP button", |app| {
            beside(app, "[x] VIP", "[x] VIP")
        })?;
        client.click_scrolled("Down of the Battle button", |app| {
            beside(app, "[x] Battle", "Down")
        })?;
        client.click("Close", |app| button_captioned(app, "Close"))?;
        client.wait("the closed window", |app| {
            !app.world().resource::<Manager>().open
        })?;
        // The battle button changes places with the spellbook.
        let mut expected = DEFAULT.to_vec();
        expected.retain(|id| *id != "vip");
        expected.swap(1, 2);
        assert_eq!(expected[..3], ["shell.skills", "shell.spells", "battle"]);
        assert_eq!(row(&mut client)?, expected);
        saved(&mut client)?;
        drop(client);

        let mut client = started(&path)?;
        assert_eq!(row(&mut client)?, expected, "after the restart");
        client.click("Manage", |app| find(app, MANAGE))?;
        client.click("Restore defaults", |app| {
            button_captioned(app, "Restore defaults")
        })?;
        assert_eq!(row(&mut client)?, DEFAULT);
        saved(&mut client)?;
        drop(client);

        let mut client = started(&path)?;
        assert_eq!(row(&mut client)?, DEFAULT, "the defaults after the restart");
        Ok(())
    })
}

#[test]
fn the_window_stays_in_reach_without_its_button_in_the_grid() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            let rest = DEFAULT.iter().filter(|id| **id != MANAGE);
            owner.settings.preferences.toolbar_order =
                Some(rest.map(|id| (*id).to_owned()).collect());
            Ok(())
        })?;
        client.click("Manage", |app| find(app, "Manage"))?;
        assert!(client.app.world().resource::<Manager>().open);
        Ok(())
    })
}
