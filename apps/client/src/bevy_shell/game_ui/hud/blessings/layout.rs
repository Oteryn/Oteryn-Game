//! The parts of the blessings window stand where Tibia's own window has them.
use super::{
    super::{BLESSINGS, Owned, Rules, Slot},
    batch17_ankh::{blessing_server, blessings_asked, toggle},
};
use crate::bevy_shell::{
    click_harness::{TestResult, options_page::named, scenario},
    game_ui::live_client_tests::batch17_script::Played,
};
use bevy::prelude::*;

const SCREENS: [[u32; 2]; 2] = [[1444, 1328], [1024, 768]];

fn only<C: Component>(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world.query_filtered::<Entity, With<C>>().iter(world).next()
}

fn place(world: &World, entity: Entity) -> Option<Rect> {
    let node = world.get::<ComputedNode>(entity)?;
    let place = world.get::<UiGlobalTransform>(entity)?;
    Some(Rect::from_center_size(place.translation, node.size()))
}

fn holds(outer: Rect, inner: Rect) -> bool {
    outer.min.cmple(inner.min + 0.5).all() && outer.max.cmpge(inner.max - 0.5).all()
}

/// The visible texts that leave the window.
fn cut(app: &mut App, window: Entity) -> TestResult<Vec<String>> {
    let world = app.world_mut();
    let outer = place(world, window).ok_or("window place")?;
    let texts: Vec<Entity> = world
        .query::<(Entity, &Text, &InheritedVisibility, &ComputedNode)>()
        .iter(world)
        .filter(|(_, text, seen, node)| !text.0.is_empty() && seen.get() && node.size().x > 0.)
        .map(|(entity, ..)| entity)
        .collect();
    let mut left = Vec::new();
    for text in texts {
        let mut above = Some(text);
        while let Some(entity) = above
            && entity != window
        {
            above = world.get::<ChildOf>(entity).map(ChildOf::parent);
        }
        if above.is_some()
            && !place(world, text).is_some_and(|inner| holds(outer, inner))
            && let Some(text) = world.get::<Text>(text)
        {
            left.push(text.0.clone());
        }
    }
    Ok(left)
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
            let mut slots: Vec<Rect> = slots
                .into_iter()
                .filter_map(|slot| place(world, slot))
                .collect();
            slots.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
            assert_eq!(slots.len(), 8);
            for (index, slot) in slots.iter().enumerate() {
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
