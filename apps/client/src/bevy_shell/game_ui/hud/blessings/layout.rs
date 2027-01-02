//! The parts of the blessings window stand where Tibia's own window has them.
use super::{
    super::{BLESSINGS, Owned, Rules, Slot},
    batch17_ankh::{blessing_server, blessings_asked, toggle},
};
use crate::bevy_shell::game_ui::parts::HoverText;
use crate::bevy_shell::{
    click_harness::{TestResult, options_page::named, scenario},
    game_ui::live_client_tests::{
        batch17_script::Played,
        layout::{SCREENS, cut, holds, place},
    },
};
use bevy::prelude::*;

/// The names that the pointer reads from left to right.
const ORDER: [&str; 8] = [
    "Twist of Fate",
    "The Wisdom of Solitude",
    "The Spark of the Phoenix",
    "The Fire of the Suns",
    "The Spiritual Shielding",
    "The Embrace of Tibia",
    "Heart of the Mountain",
    "Blood of the Mountain",
];

fn only<C: Component>(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world.query_filtered::<Entity, With<C>>().iter(world).next()
}

#[test]
fn the_blessings_window_has_the_places_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            // The first request is refused; the second opening asks again.
            let mut refused = false;
            let mut played = Played::new(size, &[6, 199], &[], move |kind, payload| {
                blessing_server(kind, payload, &mut refused)
            })?;
            toggle(&mut played)?;
            blessings_asked(&mut played)?;
            toggle(&mut played)?;
            toggle(&mut played)?;
            blessings_asked(&mut played)?;
            let client = &mut played.client;
            client.wait("the eight blessings", |app| {
                let world = app.world_mut();
                world.query_filtered::<(), With<Slot>>().iter(world).count() == BLESSINGS.len()
            })?;
            let (window, outer) =
                client.shown("the window", |app| named(app, "Blessings window"))?;
            assert_eq!(outer.width(), 615.);
            let screen = Vec2::new(size[0] as f32, size[1] as f32);
            assert!((outer.center().x - screen.x / 2.).abs() <= 1., "{outer:?}");
            assert!(holds(Rect::from_corners(Vec2::ZERO, screen), outer));

            let (_, owned) = client.shown("the blessings", only::<Owned>)?;
            assert_eq!(owned.min - outer.min, Vec2::new(16., 29.));
            assert_eq!(owned.size(), Vec2::new(583., 125.));
            let world = client.app.world_mut();
            let slots: Vec<Entity> = world
                .query_filtered::<Entity, With<Slot>>()
                .iter(world)
                .collect();
            let mut slots: Vec<(Rect, String)> = slots
                .into_iter()
                .filter_map(|slot| {
                    let name = world.get::<HoverText>(slot)?.0.clone();
                    Some((place(world, slot)?, name))
                })
                .collect();
            slots.sort_by(|(a, _), (b, _)| a.min.x.total_cmp(&b.min.x));
            let names: Vec<&str> = slots.iter().map(|(_, name)| name.as_str()).collect();
            assert_eq!(names, ORDER);
            for (index, (slot, _)) in slots.iter().enumerate() {
                assert_eq!(slot.size(), Vec2::splat(66.));
                let left = 10. + 71. * index as f32;
                assert_eq!(slot.min - owned.min, Vec2::new(left, 27.));
            }

            client.shown("the rules", only::<Rules>)?;
            let (_, line) =
                client.shown("the separator", |app| named(app, "blessings.separator"))?;
            assert_eq!(line.size(), Vec2::new(583., 2.));
            let (_, close) = client.shown("Close", |app| named(app, "blessings.close"))?;
            assert_eq!(close.size(), Vec2::new(43., 20.));
            assert_eq!(outer.max - close.max, Vec2::splat(16.));
            assert_eq!(close.min.y - line.max.y, 10.);
            assert_eq!(cut(&mut client.app, window)?, Vec::<String>::new());

            client.click("Close", |app| named(app, "blessings.close"))?;
            client.wait("the closed window", |app| {
                named(app, "Blessings window").is_some_and(|window| {
                    app.world()
                        .get::<InheritedVisibility>(window)
                        .is_none_or(|seen| !seen.get())
                        || place(app.world(), window).is_none_or(|place| place.width() == 0.)
                })
            })?;
        }
        Ok(())
    })
}
