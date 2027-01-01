//! The trackers by the player's mouse in the whole client, at both window sizes.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        batch17_script::{Answer, Played, fault},
        batch33_window::{button_in, texts_in},
    },
    gameplay_dialogs::popup::PopupEntry,
};
use oteryn_client_runtime::cyclopedia_tracker::{
    CAPABILITY_CYCLOPEDIA_TRACKER_V1, COMMAND_TYPE_BESTIARY_TRACKER, TrackerEntry, TrackerSnapshot,
    encode_snapshot,
};

const WINDOW: &str = "bestiary_tracker.window";
const KIND: u32 = COMMAND_TYPE_BESTIARY_TRACKER;

/// The row of the creature or boss with this name.
pub(in crate::bevy_shell::game_ui) fn row(app: &mut App, boss: bool, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Row)>()
        .iter(world)
        .find_map(|(entity, row)| (row.boss == boss && row.name == name).then_some(entity))
}

/// The names in the window from top to bottom.
fn names(app: &mut App) -> Vec<String> {
    texts_in(app, WINDOW)
        .lines()
        .filter(|line| ["Bear", "Rat", "Wolf"].contains(line))
        .map(str::to_owned)
        .collect()
}

fn order(played: &mut Played, wanted: [&str; 3]) -> TestResult {
    played.wait(&format!("{wanted:?}"), |app| names(app) == wanted)
}

fn menu(app: &mut App) -> bool {
    let world = app.world_mut();
    world.query::<&PopupEntry>().iter(world).next().is_some()
}

fn press(played: &mut Played, caption: &str) -> TestResult {
    played
        .client
        .scroll_sidebar_to(caption, |app| button_in(app, WINDOW, caption))?;
    played
        .client
        .click(caption, |app| button_in(app, WINDOW, caption))
}

/// `gameplay_transport/cyclopedia_tracker.rs` of dispatch-progression answers with the tracker.
fn server(kind: u32, _: &[u8]) -> Result<Answer, String> {
    if kind != KIND {
        return Ok(Answer::reject(Vec::new()));
    }
    let entries = [("rat", 4), ("bear", 20), ("wolf", 250)]
        .map(|(name, kill_count)| TrackerEntry {
            creature_key: format!("oteryn:creature.{name}"),
            kill_count,
            thresholds: [5, 25, 250],
            completed: kill_count == 250,
        })
        .into();
    encode_snapshot(&TrackerSnapshot {
        boss: false,
        entries,
    })
    .map(Answer::accept)
    .ok_or_else(|| fault("tracker"))
}

#[test]
fn the_player_orders_the_tracker_by_its_menu_and_the_order_stays() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = Played::new(size, &[CAPABILITY_CYCLOPEDIA_TRACKER_V1], &[], server)?;
            played.open("bestiary_tracker")?;
            // The fewest kills to the last goal come first, each with its portrait and three bars.
            order(&mut played, ["Wolf", "Bear", "Rat"])?;
            let bars = {
                let world = played.client.app.world_mut();
                world
                    .query::<&super::super::bestiary::bars::KillBar>()
                    .iter(world)
                    .count()
            };
            assert_eq!(bars, 9);

            press(&mut played, "...")?;
            played.client.choose("sort by name")?;
            order(&mut played, ["Bear", "Rat", "Wolf"])?;
            press(&mut played, "...")?;
            played.client.choose("sort by descending")?;
            order(&mut played, ["Wolf", "Rat", "Bear"])?;
            assert!(!menu(&mut played.client.app));

            // A click beside the menu closes it and changes nothing.
            press(&mut played, "...")?;
            played.wait("the menu", menu)?;
            played
                .client
                .player_click_at(Vec2::new(size[0] as f32 / 2., size[1] as f32 * 0.75))?;
            played.wait("the closed menu", |app| !menu(app))?;
            order(&mut played, ["Wolf", "Rat", "Bear"])?;

            press(&mut played, "×")?;
            played.wait("the closed window", |app| texts_in(app, WINDOW).is_empty())?;
            played.open("bestiary_tracker")?;
            order(&mut played, ["Wolf", "Rat", "Bear"])?;
        }
        Ok(())
    })
}

/// The trackers have the title bar of the other widgets, which folds them.
#[test]
fn the_title_bar_of_a_tracker_has_one_line_and_folds_it() -> TestResult {
    use crate::bevy_shell::game_ui::hud_panes::{HEADER, tracker};
    use oteryn_client_ui::localization::{Language, with_language};

    fn height(world: &World, entity: Entity) -> Option<f32> {
        let node = world.get::<ComputedNode>(entity)?;
        Some(node.size().y * node.inverse_scale_factor)
    }
    /// The heights of the bar, of its title and of the whole window.
    fn heights(app: &mut App) -> Option<[f32; 3]> {
        let world = app.world_mut();
        let (bar, root) = world
            .query_filtered::<(Entity, &ChildOf), With<tracker::Bar>>()
            .iter(world)
            .next()
            .map(|(bar, root)| (bar, root.parent()))?;
        let title = world
            .get::<Children>(bar)?
            .iter()
            .find(|part| world.get::<Text>(*part).is_some())?;
        Some([
            height(world, bar)?,
            height(world, title)?,
            height(world, root)?,
        ])
    }
    /// Every part of the window with its height.
    fn parts(app: &mut App) -> String {
        let world = app.world_mut();
        let root = world
            .query_filtered::<&ChildOf, With<tracker::Bar>>()
            .iter(world)
            .next()
            .map(ChildOf::parent);
        let children = root.and_then(|root| world.get::<Children>(root));
        (children.into_iter().flatten())
            .map(|part| {
                let name = world.get::<Name>(*part).map(Name::as_str);
                let node = world.get::<Node>(*part).map(|node| node.display);
                format!("{name:?} {node:?} {:?}; ", height(world, *part))
            })
            .collect()
    }
    fn fold(app: &mut App) -> Option<Entity> {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<tracker::Fold>>()
            .iter(world)
            .next()
    }
    scenario(|| {
        for language in [Language::En, Language::Pl] {
            with_language(language, || -> TestResult {
                let capabilities = [CAPABILITY_CYCLOPEDIA_TRACKER_V1];
                let mut played = Played::new(SIZES[0], &capabilities, &[], server)?;
                played.open("bestiary_tracker")?;
                order(&mut played, ["Wolf", "Bear", "Rat"])?;
                // The line of an awaited answer leaves the window.
                played.wait("the last answer", |app| {
                    let waits = ["Waiting for the server", "Oczekiwanie na serwer"];
                    let world = app.world_mut();
                    !(world.query::<&Text>().iter(world))
                        .any(|text| waits.contains(&text.0.as_str()))
                })?;
                played.client.app.update();
                let [bar, title, open] = heights(&mut played.client.app).ok_or("heights")?;
                let before = parts(&mut played.client.app);
                assert!((bar - HEADER).abs() < 0.5, "{bar}");
                assert!(title <= HEADER, "the title wraps: {title}");
                assert!(open > 3. * HEADER, "{open}");

                played.client.click("the fold button", fold)?;
                played.wait("the folded tracker", |app| {
                    heights(app).is_some_and(|[.., window]| window < 20.)
                })?;
                played.client.click("the fold button", fold)?;
                played
                    .wait("the open tracker", |app| {
                        heights(app).is_some_and(|[.., window]| (window - open).abs() < 1.)
                    })
                    .map_err(|error| {
                        let app = &mut played.client.app;
                        let (now, texts) = (heights(app), parts(app));
                        format!("{error}, {open}: {now:?}, {before:?}, {texts:?}")
                    })?;
                order(&mut played, ["Wolf", "Bear", "Rat"])?;
                Ok(())
            })?;
        }
        Ok(())
    })
}
