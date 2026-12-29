//! The menu of the skills widget under the mouse: hidden bars, over a restart.
//! The skills are those of the server's skill display read (`gameplay_transport`).
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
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

/// The skill rows without their bar, and whether the level bar is shown.
fn bars(app: &mut App) -> (Vec<usize>, bool) {
    let world = app.world_mut();
    let mut hidden: Vec<usize> = world
        .query::<(&Track, &Node)>()
        .iter(world)
        .filter(|(_, node)| node.display == Display::None)
        .map(|(track, _)| track.0)
        .collect();
    hidden.sort_unstable();
    let level = world
        .query_filtered::<&ChildOf, With<LevelFill>>()
        .iter(world)
        .filter_map(|parent| world.get::<Node>(parent.parent()))
        .any(|node| node.display == Display::Flex);
    (hidden, level)
}

fn open(client: &mut Client) -> TestResult {
    client.player_right_click("the head of the skills", |app| {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<Header>>()
            .single(world)
            .ok()
    })?;
    client.wait("the menu of the skills", |app| super::entries(app) > 0)
}

fn choose(client: &mut Client, caption: &str) -> TestResult {
    open(client)?;
    client.choose(caption)
}

const ROWS: [&str; 8] = [
    "Magic",
    "Fist",
    "Club",
    "Sword",
    "Axe",
    "Distance",
    "Shielding",
    "Fishing",
];

#[test]
fn the_menu_checks_each_bar_and_hidden_bars_stay_after_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let mut client = started(&path)?;
        reads(&mut client, &ROWS)?;
        open(&mut client)?;
        assert_eq!(
            client.menu_rows(),
            [
                "Reset Experience Counter",
                "-",
                "Level [x]",
                "Stamina [x]",
                "Magic [x]",
                "Fist [x]",
                "Club [x]",
                "Sword [x]",
                "Axe [x]",
                "Distance [x]",
                "Shielding [x]",
                "Fishing [x]",
                "-",
                "Offence Stats",
                "Defence Stats",
                "Misc. Stats",
                "-",
                "Show all Skill Bars [x]",
            ]
        );
        client.choose("Level")?;
        client.wait("no level bar", |app| bars(app) == (vec![], false))?;
        choose(&mut client, "Show all Skill Bars")?;
        client.wait("every bar", |app| bars(app) == (vec![], true))?;
        choose(&mut client, "Show all Skill Bars")?;
        client.wait("no bar", |app| bars(app) == ((0..8).collect(), false))?;
        choose(&mut client, "Show all Skill Bars")?;
        for skill in ["Sword", "Axe", "Fist", "Level", "Axe"] {
            choose(&mut client, skill)?;
        }
        client.wait("the chosen bars", |app| bars(app) == (vec![1, 3], false))?;
        // The rows keep their places.
        reads(&mut client, &ROWS)?;
        client.wait("the settings saved", |app| {
            let settings = &app.world().non_send::<HostOwner>().settings;
            !settings.preference_save_pending()
        })?;
        drop(client);

        let mut client = started(&path)?;
        reads(&mut client, &ROWS)?;
        client.wait("the chosen bars", |app| bars(app) == (vec![1, 3], false))
    })
}
