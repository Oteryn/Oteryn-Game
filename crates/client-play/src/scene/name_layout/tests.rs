use super::*;
use crate::input::StepDir;
use crate::map::{BLACK_CELL, Draw, World};
use crate::scene::{ActorDraw, painter::Stride};
use oteryn_client_domain::world::MapTile;
use oteryn_renderer::BatchError;
use std::sync::Arc;

const OWN: EntityRef = actor(1);
const RAT: EntityRef = actor(2);

const fn actor(id: u8) -> EntityRef {
    EntityRef {
        identity: [id; 16],
        generation: 1,
    }
}

/// A flat map with a pile of `lift` pixels on the tile east of the player.
fn scene(lift: i32) -> Result<Scene, BatchError> {
    let tiles: Vec<_> = (-12..=12)
        .flat_map(|y| (-12..=12).map(move |x| (x, y)))
        .map(|at| {
            let tile = MapTile {
                under: vec![Draw {
                    cell: BLACK_CELL,
                    offset: [0, 0],
                }],
                flat: 1,
                ground: 1,
                elevation: if at == (1, 0) { lift } else { 0 },
                ..MapTile::default()
            };
            (at, tile)
        })
        .collect();
    let origin = TileCoord::new(0, 0);
    let world = Arc::new(World::builtin_with(tiles)?);
    let mut scene = Scene::centered_on(world, Some(origin), origin, StepDir::South, &[])?;
    scene.own_identity = Some(OWN.identity);
    Ok(scene)
}

fn add(scene: &mut Scene, entity: EntityRef, tile: TileCoord, displacement: i32) {
    scene.actor_draws.push(ActorDraw {
        residual: [0.; 2],
        entity,
        floor: scene.world.center().2,
        tile,
        stride: Stride::standing(tile),
        displacement: [displacement; 2],
        anchor: [displacement; 2],
        dead: false,
        draws: Vec::new(),
    });
}

#[test]
fn gauge_span_tracks_ui_scale_independently_of_map_zoom() -> Result<(), BatchError> {
    assert_eq!(gauge_span(1.), (-16., 31.));
    assert_eq!(gauge_span(2.), (-31., 62.));
    for zoom in [32, 64] {
        let mut scene = scene(0)?;
        scene.set_zoom(zoom, crate::scene::SceneSize::MAX)?;
        let place = scene.information(None, scene.own, 1., 0.);
        assert_eq!(place.width, 31.);
    }
    Ok(())
}

#[test]
fn the_name_and_the_bar_follow_the_sprite_and_not_the_tile() -> Result<(), BatchError> {
    let mut scene = scene(10)?;
    let tile = TileCoord::new(1, 0);
    add(&mut scene, RAT, tile, 8);
    let [x, y] = scene.view.tile_to_screen(tile);
    let zoom = scene.view.tile_px() as f32 / 32.;
    let point = [x + (16. - 8. - 10.) * zoom, y - (8. + 2. + 10.) * zoom];
    let place = scene.information(Some(RAT), tile, 1., 40.);
    assert_eq!(place.bar, [point[0] - 16., point[1] + 3.]);
    assert_eq!(place.name, [point[0] - 20., point[1] - 9.]);

    // The player hangs from its own sprite in the same way.
    scene.own_anchor = [4; 2];
    let [x, y] = scene.view.tile_to_screen(scene.own);
    let place = scene.information(Some(OWN), scene.own, 1., 0.);
    assert_eq!(place.bar, [x + 12. * zoom - 16., y - 6. * zoom + 3.]);
    assert_eq!(scene.information(None, scene.own, 1., 0.), place);
    Ok(())
}

#[test]
fn names_stay_at_their_creatures_in_a_crowd() -> Result<(), BatchError> {
    let mut scene = scene(0)?;
    let places: Vec<_> = (0..4)
        .map(|id: u8| {
            let tile = TileCoord::new(i32::from(id) - 2, 2);
            let entity = actor(10 + id);
            add(&mut scene, entity, tile, 0);
            scene.information(Some(entity), tile, 1., 90.)
        })
        .collect();
    let step = scene.view.tile_px() as f32;
    for pair in places.windows(2) {
        assert_eq!(pair[1].name, [pair[0].name[0] + step, pair[0].name[1]]);
        assert_eq!(pair[1].bar, [pair[0].bar[0] + step, pair[0].bar[1]]);
    }
    Ok(())
}

#[test]
fn the_name_and_the_bar_stay_in_the_view() -> Result<(), BatchError> {
    let mut scene = scene(0)?;
    let origin = scene.view.origin();
    add(&mut scene, RAT, origin, 8);
    let place = scene.information(Some(RAT), origin, 1., 90.);
    assert_eq!(place.name, [0., 0.]);
    assert_eq!(place.bar, [0., 12.]);

    // While the camera scrolls, the edge of the view is somewhere else on the map.
    scene.scroll = [5., 7.];
    let place = scene.information(Some(RAT), origin, 1., 90.);
    assert_eq!(place.name, [-5., -7.]);
    Ok(())
}

/// The icons of a creature hang from its bar: a jump of the bar is a jump of the icon.
#[test]
fn the_bar_does_not_jump_when_the_name_reaches_the_edge() -> Result<(), BatchError> {
    for zoom in [32, 64, 96] {
        let mut scene = scene(0)?;
        scene.set_zoom(zoom, crate::scene::SceneSize::MAX)?;
        let origin = scene.view.origin();
        add(&mut scene, RAT, origin, 0);
        let (_, height) = scene.view.viewport_px();
        for (tile, way) in [
            (origin, -1.),
            (
                TileCoord::new(origin.x, origin.y + (height / zoom) as i32 - 1),
                1.,
            ),
        ] {
            let mut last: Option<Information> = None;
            for step in 0..zoom {
                // The camera moves the creature over the edge, pixel by pixel.
                scene.scroll = [0., way * step as f32];
                let place = scene.information(Some(RAT), tile, 1., 40.);
                let shown = [place.name[1], place.bar[1]].map(|y| y + scene.scroll[1]);
                if let Some(last) = last {
                    for (now, before) in shown.into_iter().zip([last.name[1], last.bar[1]]) {
                        assert!(
                            (now - before).abs() <= 1.,
                            "{zoom} {way} {step}: {before} {now}"
                        );
                    }
                }
                last = Some(Information {
                    name: [0., shown[0]],
                    bar: [0., shown[1]],
                    width: 0.,
                });
            }
        }
    }
    Ok(())
}
