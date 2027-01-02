//! What the player does in the Wheel window with the mouse and the keyboard, as in OTClient.
use super::{
    super::{HOLD, Kind, State, WheelChange, parts::Combo, wording},
    batch16_clicks::{
        MASTERY, WHEEL, change, control, current, left, open, press, previewed, reads, slice_point,
        slice_says, spread, step, step_button,
    },
};
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult, player_keys::button_captioned, scenario,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    prelude::*,
    text::EditableText,
    ui::InteractionDisabled,
};
use std::time::Instant;

fn key(client: &mut Client, code: KeyCode, key: Key) -> TestResult {
    client.key(code, key.clone(), ButtonState::Pressed)?;
    client.key(code, key, ButtonState::Released)
}
fn is_open(client: &Client) -> TestResult<bool> {
    Ok(client.link()?.wheel_panel().open)
}
fn points(client: &Client, index: usize) -> TestResult<u16> {
    Ok(client.link()?.wheel_panel().points[index])
}

#[test]
fn the_right_button_fills_a_slice_by_the_held_key_and_empties_a_full_one() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            let point = slice_point(&mut live.client, MASTERY)?;
            // Alt adds one point; alone the button gives all the points that are left.
            live.client
                .key(KeyCode::AltLeft, Key::Alt, ButtonState::Pressed)?;
            live.client.player_right_click_at(point)?;
            live.client
                .key(KeyCode::AltLeft, Key::Alt, ButtonState::Released)?;
            previewed(&mut live, 7, spread(1))?;
            slice_says(&mut live, MASTERY, "1 / 75", "Revelation Mastery")?;

            live.client.player_right_click_at(point)?;
            previewed(&mut live, 7, spread(30))?;
            left(&mut live, 0)?;

            live.client.player_right_click_at(point)?;
            previewed(&mut live, 7, spread(0))?;
            left(&mut live, 30)?;
        }
        Ok(())
    })
}

#[test]
fn a_held_plus_button_adds_points_until_it_is_released() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            let point = slice_point(&mut live.client, MASTERY)?;
            live.client.player_click_at(point)?;
            let add = |app: &mut App| step_button(app, WheelChange::Add(1));
            live.client.reach("+1", add)?;
            let start = Instant::now();
            live.client.hold(ButtonState::Pressed)?;
            assert_eq!(points(&live.client, MASTERY)?, 1, "the press adds a point");
            // Each point asks for its preview, and the next one waits for no answer.
            live.client.wait("the repeated points", |app| {
                app.world()
                    .resource::<State>()
                    .seen
                    .as_ref()
                    .is_some_and(|panel| panel.points[MASTERY] >= 3)
            })?;
            assert!(start.elapsed() >= HOLD, "the repetition starts too early");
            live.client.hold(ButtonState::Released)?;
            let held = points(&live.client, MASTERY)?;
            for _ in 0..5 {
                live.client.app.update();
            }
            assert_eq!(points(&live.client, MASTERY)?, held, "the button is up");
        }
        Ok(())
    })
}

#[test]
fn enter_applies_and_closes_and_escape_drops_the_points() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            let point = slice_point(&mut live.client, MASTERY)?;
            live.client.player_click_at(point)?;
            step(&mut live.client, WheelChange::Add(1))?;
            previewed(&mut live, 7, spread(1))?;
            reads(&mut live, "Cancel")?;
            key(&mut live.client, KeyCode::Escape, Key::Escape)?;
            live.client.wait("the closed window", |app| {
                control(app, &Kind::Close).is_none()
            })?;
            assert!(!is_open(&live.client)?);
            assert_eq!(points(&live.client, MASTERY)?, 0, "Escape is Cancel");

            let mut live = open(size)?;
            let point = slice_point(&mut live.client, MASTERY)?;
            live.client.player_click_at(point)?;
            step(&mut live.client, WheelChange::Add(1))?;
            previewed(&mut live, 7, spread(1))?;
            key(&mut live.client, KeyCode::Enter, Key::Enter)?;
            let (id, asked) = live.asks("the save by Enter", WHEEL)?;
            assert_eq!(asked, change(1, 7, spread(1), &asked, true)?);
            assert!(is_open(&live.client)?, "the server has not answered yet");
            let taken = super::batch16_clicks::allocation(false, 8, spread(1), None)?;
            live.server.accept(id, &taken)?;
            super::batch16_clicks::reread(&mut live, 8, spread(1))?;
            live.client.wait("the closed window", |app| {
                control(app, &Kind::Close).is_none()
            })?;
        }
        Ok(())
    })
}

/// OK is dark until a point changes, and a refused save leaves the window open with its reason.
#[test]
fn ok_and_apply_wait_for_a_change() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            let dark = |app: &mut App, kind: &Kind| {
                control(app, kind)
                    .is_some_and(|button| app.world().get::<InteractionDisabled>(button).is_some())
            };
            for kind in [Kind::Ok, Kind::Apply] {
                assert!(
                    dark(&mut live.client.app, &kind),
                    "{kind:?} without a change"
                );
            }
            reads(&mut live, "Close")?;
            let point = slice_point(&mut live.client, MASTERY)?;
            live.client.player_click_at(point)?;
            step(&mut live.client, WheelChange::Add(1))?;
            previewed(&mut live, 7, spread(1))?;
            press(&mut live, "Apply", &Kind::Apply)?;
            let (id, _) = live.asks("the save", WHEEL)?;
            let refused = super::batch16_clicks::allocation(true, 7, spread(0), None)?;
            live.server.accept(id, &refused)?;
            current(&mut live, 7, spread(0))?;
            live.shows("The server refused the change")?;
            assert!(is_open(&live.client)?);
        }
        Ok(())
    })
}

#[test]
fn a_corner_shows_its_revelation_perk_and_the_lists_fold_into_the_summary() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            press(&mut live, "the corner of Gift of Life", &Kind::Perk(0))?;
            reads(&mut live, "50 / 250")?;
            reads(&mut live, "Stage 1 (250 points)")?;
            reads(&mut live, "Locked")?;

            press(&mut live, "+", &Kind::Fold)?;
            reads(&mut live, "Summary")?;
            // The summary keeps the heading of the vessels, without their boxes.
            reads(&mut live, "Vessels")?;
            assert!(control(&mut live.client.app, &Kind::Vessel(0)).is_none());
            press(&mut live, "-", &Kind::Fold)?;
            live.client.wait("the boxes of the vessels", |app| {
                control(app, &Kind::Vessel(0)).is_some()
            })?;
        }
        Ok(())
    })
}

/// The four vessels of a server without the newer Atelier are empty; one of them leads there.
#[test]
fn a_vessel_leads_to_the_atelier_and_its_empty_grid_says_so() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            press(&mut live, "the second vessel", &Kind::Vessel(1))?;
            reads(&mut live, "Vessel contains no gem")?;
            press(&mut live, "Change Gem", &Kind::ChangeGem(1))?;
            reads(&mut live, "There are no gems that match your filters.")?;

            // The filters stand beside each other and keep what the player chose.
            live.client.click("the qualities", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<Combo>>()
                    .iter(world)
                    .next()
            })?;
            live.client
                .click("Greater Gems", |app| button_captioned(app, "Greater Gems"))?;
            live.client.wait("the chosen quality", |app| {
                app.world().resource::<State>().gems.quality == Some(2)
            })?;
            let field = |app: &mut App| {
                let world = app.world_mut();
                let window = world.resource::<State>().window.as_ref()?.root;
                let fields: Vec<Entity> = world
                    .query_filtered::<Entity, With<EditableText>>()
                    .iter(world)
                    .collect();
                fields.into_iter().find(|field| {
                    let mut above = Some(*field);
                    while let Some(entity) = above {
                        if entity == window {
                            return true;
                        }
                        above = world.get::<ChildOf>(entity).map(ChildOf::parent);
                    }
                    false
                })
            };
            live.client.option_type("the search", field, "mana")?;
            live.client.wait("the search word", |app| {
                app.world().resource::<State>().gems.search == "mana"
            })?;
        }
        Ok(())
    })
}

#[test]
fn numbers_read_as_the_reference_writes_them() {
    assert_eq!(wording::grouped(12_345_678), "12,345,678");
    assert_eq!(wording::grouped(999), "999");
    assert_eq!(wording::price(125_000), "125k");
    assert_eq!(wording::price(2_000_001), "2,000,001");
}
