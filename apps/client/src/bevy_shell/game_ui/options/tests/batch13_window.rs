//! The Options window's buttons and lists, pressed with the pointer in the whole client.
use super::super::ChoiceCaption;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
        owner::HostOwner,
    },
    play::SettingsState,
};
use bevy::{prelude::*, ui::Checked};
use std::path::Path;

const CONTROLS: [&str; 2] = ["options.advanced", "options.page.Controls"];
const INTERFACE: &str = "options.page.Interface";
const STACK: &str = "controls.move_whole_stack";

/// What the row shows: the tick of a check box or the caption of a list.
fn reads(app: &mut App, id: &str) -> Option<String> {
    let control = named(app, id)?;
    let world = app.world_mut();
    let caption = world
        .query::<(&ChoiceCaption, &Text)>()
        .iter(world)
        .find_map(|(caption, text)| (caption.0 == id).then(|| text.0.clone()));
    Some(caption.unwrap_or_else(|| world.get::<Checked>(control).is_some().to_string()))
}

fn shows(client: &mut Client, id: &str) -> TestResult<String> {
    client.option_reach(id, |app| named(app, id))?;
    reads(&mut client.app, id).ok_or_else(|| format!("{id} is gone").into())
}

/// Opens the Options window again on the page that it was closed on.
fn reopen(client: &mut Client) -> TestResult {
    client.wait("the Options window closed", |app| {
        !app.world().non_send::<HostOwner>().modal_active()
    })?;
    client.open_options(&[])?;
    client.wait("the Options window open again", |app| {
        app.world()
            .non_send::<HostOwner>()
            .preferences_draft()
            .is_some()
    })?;
    for _ in 0..3 {
        client.app.update();
    }
    Ok(())
}

/// `client_options/options.lua`: Cancel puts the old values back, Apply keeps the new ones, and a
/// Cancel after it takes back only what was changed since.
#[test]
fn cancel_drops_the_edits_of_the_options_window_and_apply_keeps_them() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            client.open_options(&CONTROLS)?;
            let old = shows(&mut client, STACK)?;

            client.option_click(STACK)?;
            client.wait("the edited tick", |app| {
                reads(app, STACK).is_some_and(|now| now != old)
            })?;
            let new = shows(&mut client, STACK)?;
            client.option_click("options.cancel")?;
            reopen(&mut client)?;
            assert_eq!(shows(&mut client, STACK)?, old, "{size:?}: after Cancel");

            client.option_click(STACK)?;
            client.option_click("options.apply")?;
            client.option_click("options.cancel")?;
            reopen(&mut client)?;
            assert_eq!(shows(&mut client, STACK)?, new, "{size:?}: after Apply");
        }
        Ok(())
    })
}

/// The last list of a long page opens at the lower edge of the page; each of its entries has to
/// be within the player's reach there.
#[test]
fn a_list_at_the_lower_edge_of_the_page_lets_the_player_pick_its_last_entry() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            client.open_options(&["options.advanced", INTERFACE, "options.page.GameWindow"])?;
            for (index, caption) in [(2, "Corners"), (0, "None"), (1, "Frames")] {
                client.option_click("game_window.loot_style")?;
                client.option_click(&format!("game_window.loot_style.{index}"))?;
                client.wait(caption, |app| {
                    reads(app, "game_window.loot_style").as_deref() == Some(caption)
                })?;
            }
            client.option_click("options.apply")?;
            client.wait("the chosen loot style in the settings", |app| {
                let owner = app.world().non_send::<HostOwner>();
                owner.settings.preferences.game_window.loot_style == 1
            })?;
        }
        Ok(())
    })
}

/// Twelve options of two pages. A list is changed with the entry of this number, a check box with
/// a click on it.
const TWELVE: [(&str, &str, Option<usize>); 12] = [
    (CONTROLS[1], "controls.scheme", Some(1)),
    (CONTROLS[1], "controls.default_delay", None),
    (CONTROLS[1], "controls.rotation", Some(1)),
    (CONTROLS[1], "controls.turn_towards_move", None),
    (CONTROLS[1], "controls.smart_walk", None),
    (CONTROLS[1], "controls.talk_on_right_click", None),
    (CONTROLS[1], STACK, None),
    (CONTROLS[1], "controls.movement", Some(1)),
    (INTERFACE, "interface.highlight_mouse_target", None),
    (INTERFACE, "interface.confirm_copy_link", None),
    (INTERFACE, "interface.expiry_containers", None),
    (INTERFACE, "interface.tooltips", None),
];

/// A client started on the settings file, with the advanced options open.
fn started(path: &Path) -> TestResult<Client> {
    let mut client = Client::new(SIZES[1], |owner, _| {
        owner.settings = SettingsState::new(Some(path.into()));
        Ok(())
    })?;
    client.open_options(&["options.advanced"])?;
    Ok(client)
}

fn all_twelve(client: &mut Client) -> TestResult<Vec<String>> {
    let mut seen = Vec::new();
    for (page, id, _) in TWELVE {
        client.option_click(page)?;
        seen.push(shows(client, id)?);
    }
    Ok(seen)
}

#[test]
fn twelve_changed_options_are_still_changed_after_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let mut client = started(&path)?;
        let old = all_twelve(&mut client)?;
        for (page, id, entry) in TWELVE {
            client.option_click(page)?;
            client.option_click(id)?;
            if let Some(entry) = entry {
                client.option_click(&format!("{id}.{entry}"))?;
            }
        }
        let new = all_twelve(&mut client)?;
        for (((_, id, _), old), new) in TWELVE.iter().zip(&old).zip(&new) {
            assert_ne!(old, new, "{id} did not change");
        }
        client.option_click("options.ok")?;
        client.wait("the settings saved", |app| {
            let owner = app.world().non_send::<HostOwner>();
            !owner.modal_active() && !owner.settings.preference_save_pending()
        })?;
        drop(client);

        let mut client = started(&path)?;
        assert_eq!(all_twelve(&mut client)?, new);
        Ok(())
    })
}
