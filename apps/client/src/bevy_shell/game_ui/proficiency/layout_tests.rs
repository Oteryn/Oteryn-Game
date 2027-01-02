//! The Weapon Proficiency window stands where Tibia's own window has its parts.
use super::{super::Kind, press::control, window_clicks::opened};
use crate::bevy_shell::{
    click_harness::{TestResult, options_page::named, scenario},
    game_ui::live_client_tests::layout::{SCREENS, cut, holds, place},
};
use bevy::prelude::*;

#[test]
fn the_proficiency_window_has_the_places_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut played = opened(size, Some(0), 0)?;
            let client = &mut played.client;
            let (window, outer) =
                client.shown("the window", |app| named(app, "proficiency.window"))?;
            assert_eq!(outer.size(), Vec2::new(1000., 572.));
            let screen = Vec2::new(size[0] as f32, size[1] as f32);
            assert!(holds(Rect::from_corners(Vec2::ZERO, screen), outer));
            for (name, at, wanted) in [
                ("body", [16., 29.], [968., 490.]),
                ("item", [16., 29.], [202., 153.]),
                ("right", [228., 29.], [756., 490.]),
                ("levels", [228., 29.], [756., 39.]),
                ("perks", [228., 78.], [756., 354.]),
                ("details", [228., 442.], [756., 77.]),
                ("footer", [16., 536.], [968., 20.]),
            ] {
                let name = format!("proficiency.{name}");
                let part = client.shown(&name, |app| named(app, &name))?.1;
                assert_eq!(
                    (part.min - outer.min, part.size()),
                    (Vec2::from(at), Vec2::from(wanted)),
                    "{name}"
                );
            }
            // Right of the two levels each of the three fields is one undivided part.
            let world = client.app.world_mut();
            let rest: Vec<Entity> = world
                .query::<(Entity, &Name)>()
                .iter(world)
                .filter_map(|(entity, name)| {
                    (name.as_str() == "proficiency.rest").then_some(entity)
                })
                .collect();
            assert_eq!(rest.len(), 3);
            for part in rest {
                let part = place(client.app.world(), part).ok_or("its place")?;
                assert!(
                    (part.width() - 540.).abs() <= 1.
                        && (part.max.x - outer.min.x - 984.).abs() <= 1.,
                    "{part:?}"
                );
            }
            // Two perks stand in the upper and the lower half, a lone one in the middle.
            for (perk, middle) in [
                (Kind::Perk(0, 0), 89.),
                (Kind::Perk(0, 1), 265.),
                (Kind::Perk(1, 0), 177.),
            ] {
                let icon = control(&mut client.app, |kind| kind == perk).ok_or("a perk")?;
                let icon = place(client.app.world(), icon).ok_or("its place")?;
                let center = icon.center().y - outer.min.y - 78.;
                assert!((center - middle).abs() <= 1., "{perk:?}: {center}");
            }
            assert_eq!(cut(&mut client.app, window)?, Vec::<String>::new());
        }
        Ok(())
    })
}
