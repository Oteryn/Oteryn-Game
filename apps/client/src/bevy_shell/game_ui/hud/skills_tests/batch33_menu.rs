//! The menu of the skills widget under the mouse: hidden and moved rows, over a restart.
//! The skills are those of the server's skill display read (`gameplay_transport`).
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
        game_ui::GameRegions,
    },
    play::SettingsState,
};
use bevy::ui::UiGlobalTransform;
use std::path::Path;

/// The arrow at the lower end of the widget; with it in view, the whole widget is.
fn arrow(app: &mut App) -> Option<Entity> {
    let world = app.world();
    let mut current = world.resource::<GameRegions>().skills;
    loop {
        current = world.get::<ChildOf>(current)?.parent();
        let found = world.get::<Children>(current)?.iter().find(|part| {
            world
                .get::<Name>(*part)
                .is_some_and(|name| name.as_str() == "Scroll down")
        });
        if found.is_some() {
            return found;
        }
    }
}

/// The names of the skill rows from the top down.
fn rows(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let shown: Vec<usize> = world
        .query::<(&Slot, &Node)>()
        .iter(world)
        .filter(|(_, node)| node.display != Display::None)
        .map(|(slot, _)| slot.0)
        .collect();
    let mut rows: Vec<(i32, String)> = world
        .query::<(&Label, &Text, &UiGlobalTransform)>()
        .iter(world)
        .filter(|(label, ..)| shown.contains(&label.0))
        .map(|(_, text, at)| (at.translation.y.round() as i32, text.0.clone()))
        .collect();
    rows.sort_unstable();
    rows.into_iter().map(|(_, name)| name).collect()
}

fn reads(client: &mut Client, expected: &[&str]) -> TestResult {
    client
        .wait("the skill rows", |app| rows(app) == expected)
        .map_err(|error| format!("{error}: {:?}, not {expected:?}", rows(&mut client.app)).into())
}

fn started(path: &Path) -> TestResult<Client> {
    let mut client = Client::new(SIZES[1], |owner, outbox| {
        owner.settings = SettingsState::new(Some(path.into()));
        owner.settings.preferences.tooltips_enabled = false;
        outbox.bevy_hud_skills_fixture()?;
        Ok(())
    })?;
    client.scroll_sidebar_to("the skills widget", arrow)?;
    Ok(client)
}

fn toggle(client: &mut Client, skill: &str) -> TestResult {
    let name = format!("Toggle {skill}");
    client.click_scrolled(&name, |app| named(app, &name))
}

#[test]
fn a_hidden_row_and_two_moved_rows_stay_after_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let mut client = started(&path)?;
        reads(
            &mut client,
            &[
                "Magic",
                "Fist",
                "Club",
                "Sword",
                "Axe",
                "Distance",
                "Shielding",
                "Fishing",
            ],
        )?;
        client.player_right_click("the head of the skills", |app| {
            let world = app.world_mut();
            world
                .query_filtered::<Entity, With<Header>>()
                .single(world)
                .ok()
        })?;
        client.wait("the menu of the skills", |app| {
            named(app, "Toggle Magic")
                .and_then(|entity| app.world().get::<ComputedNode>(entity))
                .is_some_and(|node| node.size().cmpgt(Vec2::ZERO).all())
        })?;
        // One click opens one menu: the zoom menu of the window would cover this one.
        assert!(named(&mut client.app, "window.menu").is_none());
        toggle(&mut client, "Sword")?;
        // A row that comes back comes last.
        for skill in ["Fist", "Axe"] {
            toggle(&mut client, skill)?;
            client.wait("the hidden row", |app| rows(app).len() == 6)?;
            toggle(&mut client, skill)?;
        }
        let expected = [
            "Magic",
            "Club",
            "Distance",
            "Shielding",
            "Fishing",
            "Fist",
            "Axe",
        ];
        reads(&mut client, &expected)?;
        client.wait("the settings saved", |app| {
            let settings = &app.world().non_send::<HostOwner>().settings;
            !settings.preference_save_pending()
        })?;
        drop(client);

        reads(&mut started(&path)?, &expected)
    })
}
