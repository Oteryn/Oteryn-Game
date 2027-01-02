//! The three pages of the Wheel stand where Tibia's own window has them.
use super::super::{Control, Kind, State, parts::Cell};
use super::{batch16_clicks::control, batch26_workshop::three_gems};
use crate::bevy_shell::{
    click_harness::{Client, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::{
        batch23_answers::text_where,
        layout::{SCREENS, cut, holds, place},
    },
};
use bevy::prelude::*;

fn part(client: &mut Client, name: &str) -> TestResult<Rect> {
    Ok(client.shown(name, |app| named(app, name))?.1)
}

/// The open tab and every control of the window.
fn controls(app: &mut App) -> String {
    let world = app.world_mut();
    let tab = world.resource::<State>().tab;
    let found: Vec<&Kind> = world
        .query::<&Control>()
        .iter(world)
        .map(|control| &control.0)
        .collect();
    format!("{tab} {found:?}")
}

/// How far the second cell of the open grid is from the first one.
fn pitch(client: &mut Client) -> TestResult<f32> {
    let world = client.app.world_mut();
    let mut at = |wanted: usize| {
        let cell = world
            .query::<(Entity, &Cell)>()
            .iter(world)
            .find_map(|(entity, cell)| (cell.index() == Some(wanted)).then_some(entity))?;
        place(world, cell)
    };
    let (Some(first), Some(second)) = (at(0), at(1)) else {
        return Err("two cells".into());
    };
    assert_eq!(first.min.y, second.min.y);
    Ok(second.min.x - first.min.x)
}

#[test]
fn the_wheel_window_has_the_places_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut played = three_gems(size)?;
            played.open("wheel")?;
            let client = &mut played.client;
            let (window, outer) = client.shown("the window", |app| named(app, "wheel.window"))?;
            assert_eq!(outer.size(), Vec2::new(1000., 645.));
            let screen = Vec2::new(size[0] as f32, size[1] as f32);
            assert!(holds(Rect::from_corners(Vec2::ZERO, screen), outer));
            for (name, at, wanted) in [
                ("wheel.tabs", Vec2::new(16., 29.), Vec2::new(968., 36.)),
                ("wheel.page", Vec2::new(16., 70.), Vec2::new(968., 522.)),
                ("wheel.footer", Vec2::new(16., 609.), Vec2::new(968., 20.)),
            ] {
                let place = part(client, name)?;
                assert_eq!(
                    (place.min - outer.min, place.size()),
                    (at, wanted),
                    "{name}"
                );
            }

            played.reads("Wheel preview unavailable for the current scope or state.")?;
            played.press("Gem Atelier")?;
            // The four closed vessels at the end are not shown.
            let mut found = String::new();
            played
                .wait("the vessels", |app| {
                    found = controls(app);
                    control(app, &Kind::Vessel(7)).is_some()
                        && control(app, &Kind::Reveal(2)).is_some()
                })
                .map_err(|error| format!("{error}; controls {found}"))?;
            let client = &mut played.client;
            let row = part(client, "wheel.vessels")?;
            assert_eq!(row.min - outer.min, Vec2::new(21., 99.));
            assert_eq!(row.size(), Vec2::new(958., 114.));
            let gems = part(client, "wheel.gems")?;
            assert_eq!(gems.min - outer.min, Vec2::new(167., 248.));
            assert_eq!(gems.size(), Vec2::new(666., 344.));
            // A vessel is as wide as the mods its gem can have.
            let world = client.app.world_mut();
            let found: Vec<(Entity, u8)> = world
                .query::<(Entity, &Control)>()
                .iter(world)
                .filter_map(|(entity, control)| match control.0 {
                    Kind::Vessel(slot) => Some((entity, slot)),
                    _ => None,
                })
                .collect();
            let mut widths = [0.; 8];
            for (entity, slot) in found {
                let vessel = place(world, entity).ok_or("a vessel")?;
                assert!(holds(row, vessel), "vessel {slot}");
                widths[usize::from(slot)] = vessel.width();
            }
            let [lesser, regular, greater, ..] = widths;
            assert!(lesser > 0., "{widths:?}");
            assert!((regular - 2. * lesser).abs() <= 2., "{widths:?}");
            assert!((greater - 3. * lesser).abs() <= 2., "{widths:?}");
            assert_eq!(pitch(client)?, 165.);
            assert_eq!(cut(&mut client.app, window)?, Vec::<String>::new());

            played.press("Fragment Workshop")?;
            let client = &mut played.client;
            let mods = part(client, "wheel.mods")?;
            assert_eq!(mods.min - outer.min, Vec2::new(373., 95.));
            assert_eq!(mods.size(), Vec2::new(611., 497.));
            for (name, height, top) in [
                ("Bonus Summary", 60., 70.),
                ("Enhance Mod Grade", 457., 135.),
            ] {
                let heading = |app: &mut App| {
                    let title = text_where(app, |text| text == name)?;
                    let head = app.world().get::<ChildOf>(title)?.parent();
                    Some(app.world().get::<ChildOf>(head)?.parent())
                };
                let (_, place) = client.shown(name, heading)?;
                assert_eq!(place.min - outer.min, Vec2::new(16., top), "{name}");
                assert_eq!(place.size(), Vec2::new(352., height), "{name}");
            }
            client.wait("the mods", |app| {
                let world = app.world_mut();
                world
                    .query::<&Cell>()
                    .iter(world)
                    .any(|cell| cell.index() == Some(1))
            })?;
            assert_eq!(pitch(client)?, 121.);
            assert_eq!(cut(&mut client.app, window)?, Vec::<String>::new());
        }
        Ok(())
    })
}
