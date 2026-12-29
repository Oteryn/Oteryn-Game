use super::*;
use crate::{
    input::StepDir,
    map::{MapTile, TARGET_CELL, World},
};
use std::sync::Arc;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const RAT: oteryn_session::EntityRef = oteryn_session::EntityRef {
    identity: [7; 16],
    generation: 1,
};

fn draw(cell: u16, offset: [i32; 2]) -> Draw {
    Draw { cell, offset }
}

fn tile(x: i32, y: i32) -> TileCoord {
    TileCoord::new(x, y)
}

/// The item on (2, 1) can light up, and the tile lifts who stands on it by 8 pixels.
fn scene() -> Result<Scene, oteryn_renderer::BatchError> {
    let item = MapTile {
        elevation: 8,
        hovered: vec![draw(TARGET_CELL, [-4, -4])],
        ..MapTile::default()
    };
    let world = Arc::new(World::builtin_with([((2, 1), item)])?);
    Scene::centered_on(world, Some(tile(0, 0)), tile(0, 0), StepDir::South, &[])
}

/// A creature hides the item, the player shows only without another creature, a bare tile and a
/// creature without health show nothing.
#[test]
fn a_creature_lights_up_before_the_item_below_it() -> TestResult {
    let mut scene = scene()?;
    let zoom = scene.view().tile_px() as f32 / 32.;
    let [x, y] = scene.view().tile_to_screen(tile(2, 1));
    let item = scene.hovered(tile(2, 1)).ok_or("item")?;
    assert_eq!((item.corner, item.own), ([x, y], false));
    assert_eq!(item.draws, [draw(TARGET_CELL, [-4, -4])]);
    assert_eq!(scene.hovered(tile(3, 1)), None);
    assert!(scene.hovered(tile(0, 0)).ok_or("player")?.own);

    let rat = super::super::ActorDraw {
        residual: [0.25, 0.],
        entity: RAT,
        floor: scene.world.center().2,
        tile: tile(2, 1),
        stride: super::super::painter::Stride::standing(tile(2, 1)),
        displacement: [0; 2],
        anchor: [0; 2],
        dead: false,
        draws: vec![draw(MARKER_CELL, [0, 0])],
    };
    scene.actor_draws.push(rat);
    let shown = scene.hovered(tile(2, 1)).ok_or("rat")?;
    assert_eq!(shown.corner, [x - 7.75 * zoom, y - 8. * zoom]);
    assert_eq!(shown.draws, [draw(MARKER_CELL, [0, 0])]);
    scene.actor_draws[0].dead = true;
    assert_eq!(scene.hovered(tile(2, 1)), Some(item));
    scene.actor_draws[0].tile = tile(0, 0);
    scene.actor_draws[0].dead = false;
    assert!(!scene.hovered(tile(0, 0)).ok_or("rat")?.own);
    Ok(())
}

#[test]
fn the_silhouette_joins_the_cells_of_a_large_thing() -> TestResult {
    let scene = scene()?;
    let cells = [draw(TARGET_CELL, [-32, 0]), draw(MARKER_CELL, [0, 0])];
    let shape = silhouette(scene.atlas(), &cells).ok_or("shape")?;
    assert_eq!((shape.corner, shape.size), ([-32, 0], [64, 32]));
    let alpha = |cell: u16, x: usize, y: usize| -> Result<u8, Box<dyn std::error::Error>> {
        let atlas = scene.atlas();
        let [u, v, ..] = atlas.uv_rect(cell)?;
        let left = (u * atlas.width() as f32).round() as usize + x;
        let top = (v * atlas.height() as f32).round() as usize + y;
        Ok(atlas.rgba()[(top * atlas.width() as usize + left) * 4 + 3])
    };
    for (x, y) in [(0, 0), (5, 5), (16, 16), (31, 31)] {
        for (cell, left) in [(TARGET_CELL, 0), (MARKER_CELL, 32)] {
            let pixel = &shape.rgba[(y * 64 + left + x) * 4..][..4];
            assert_eq!(
                pixel,
                [255, 255, 255, alpha(cell, x, y)?],
                "{cell} ({x}, {y})"
            );
        }
    }
    assert_eq!(silhouette(scene.atlas(), &[]), None);
    Ok(())
}
