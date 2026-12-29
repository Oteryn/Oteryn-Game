use super::*;
use crate::map::TARGET_CELL;
use oteryn_renderer::world::PALETTE_CELL;
use oteryn_session::EntityRef;

const GROUND: u16 = BLACK_CELL;
const ITEM: u16 = TARGET_CELL;
const ACTOR: u16 = MARKER_CELL;
const TOP: u16 = PALETTE_CELL;
const RAT: EntityRef = EntityRef {
    identity: [7; 16],
    generation: 1,
};

fn draw(cell: u16) -> Draw {
    Draw {
        cell,
        offset: [0, 0],
    }
}

/// Every tile has a ground, an item and a top item; `change` alters some of them.
fn scene(change: impl Fn((i32, i32), &mut MapTile)) -> Result<Scene, BatchError> {
    let tiles = (-12..=12).flat_map(|y| {
        (-12..=12).map(move |x| {
            let tile = MapTile {
                under: vec![draw(GROUND), draw(ITEM)],
                over: vec![draw(TOP)],
                flat: 1,
                ground: 1,
                ..MapTile::default()
            };
            ((x, y), tile)
        })
    });
    let tiles: Vec<_> = tiles
        .map(|(at, mut tile)| {
            change(at, &mut tile);
            (at, tile)
        })
        .collect();
    let origin = TileCoord::new(0, 0);
    let world = Arc::new(World::builtin_with(tiles)?);
    let mut scene = Scene::centered_on(world, Some(origin), origin, StepDir::South, &[])?;
    scene.own_draws = Some(Vec::new());
    Ok(scene)
}

fn actor(scene: &Scene, stride: Stride, tile: TileCoord) -> ActorDraw {
    let offset = stride.offset.map(|v| v as i32);
    ActorDraw {
        residual: [0.; 2],
        entity: RAT,
        floor: scene.world.center().2,
        tile,
        stride,
        displacement: [0; 2],
        anchor: [0; 2],
        dead: false,
        draws: vec![Draw {
            cell: ACTOR,
            offset,
        }],
    }
}

/// When the first quad with this cell was painted on `tile`.
fn turn(scene: &Scene, cell: u16, tile: TileCoord) -> Result<usize, Box<dyn std::error::Error>> {
    let uv = scene.atlas().uv_rect(cell)?;
    let at = scene.view().tile_to_screen(tile);
    scene
        .sprites()
        .instances()
        .iter()
        .position(|quad| quad.uv == uv && quad.position == at)
        .ok_or_else(|| format!("cell {cell} is not painted on {tile:?}").into())
}

fn visual(scene: &Scene, tile: Option<TileCoord>, size: f32) -> FloorVisual {
    FloorVisual {
        floor: scene.world.center().2,
        tile,
        quads: vec![QuadInstance {
            position: [0.; 2],
            size: [size; 2],
            uv: [0.; 4],
        }],
        alpha: 255,
    }
}

/// `Tile::draw`: ground, items, creatures, effects, top items; missiles over the whole floor.
#[test]
fn a_tile_is_painted_in_the_order_of_the_reference_client() -> Result<(), Box<dyn std::error::Error>>
{
    let mut scene = scene(|_, _| {})?;
    let tile = TileCoord::new(2, 1);
    let rat = actor(&scene, Stride::standing(tile), tile);
    scene.actor_draws.push(rat);
    scene.actor_squares.push(ActorSquares {
        entity: RAT,
        tile,
        squares: vec![Square {
            inset: 0,
            side: 32,
            colour: [5, 0, 0],
        }],
    });
    scene.floor_visuals = vec![visual(&scene, None, 7.), visual(&scene, Some(tile), 5.)];
    scene.rebuild_sprites()?;
    let quads = scene.sprites().instances();
    let sized = |size: f32| quads.iter().position(|quad| quad.size == [size; 2]);
    let red = palette_uv(scene.atlas(), [5, 0, 0]);
    let turns = [
        Some(turn(&scene, GROUND, tile)?),
        Some(turn(&scene, ITEM, tile)?),
        quads.iter().position(|quad| quad.uv == red),
        Some(turn(&scene, ACTOR, tile)?),
        sized(5.),
        Some(turn(&scene, TOP, tile)?),
        Some(turn(&scene, ITEM, TileCoord::new(3, 1))?),
        Some(turn(&scene, TOP, TileCoord::new(6, 4))?),
        sized(7.),
    ];
    assert!(turns.iter().all(Option::is_some), "{turns:?}");
    assert!(turns.is_sorted(), "{turns:?}");
    Ok(())
}

/// `Creature::draw` returns at once for a creature without health.
#[test]
fn a_dead_actor_is_not_painted() -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = scene(|_, _| {})?;
    let tile = TileCoord::new(2, 1);
    let mut rat = actor(&scene, Stride::standing(tile), tile);
    rat.dead = true;
    scene.actor_draws.push(rat);
    scene.rebuild_sprites()?;
    assert!(turn(&scene, ACTOR, tile).is_err());
    Ok(())
}

/// `Creature::updateWalkingTile`: the tile of the lower right pixel paints a walking figure.
#[test]
fn a_step_is_painted_by_the_tile_the_figure_stands_on() {
    let tile = TileCoord::new(10, 10);
    let painted = |step: [i32; 2], left: f32| {
        let offset = step.map(|v| -v as f32 * left);
        let stride = Stride::walking(tile, step, offset, [8; 2]);
        let at = [stride.painted.x - tile.x, stride.painted.y - tile.y];
        (at, stride.behind)
    };
    // East and south: the tile left behind until the feet are over the edge.
    assert_eq!(painted([1, 0], 32.), ([-1, 0], false));
    assert_eq!(painted([1, 0], 23.), ([0, 0], false));
    assert_eq!(painted([0, 1], 32.), ([0, -1], false));
    // West and north: likewise.
    assert_eq!(painted([-1, 0], 31.), ([1, 0], false));
    assert_eq!(painted([-1, 0], 8.), ([0, 0], false));
    assert_eq!(painted([0, -1], 31.), ([0, 1], false));
    // North west in front of what it passes, south east behind it, for half of the step.
    assert_eq!(painted([-1, -1], 32.), ([0, 0], false));
    assert_eq!(painted([-1, -1], 16.), ([1, 1], false));
    assert_eq!(painted([1, 1], 20.), ([-1, -1], false));
    assert_eq!(painted([1, 1], 8.), ([0, 0], false));
    // North east and south west: behind the items of any tile but its own.
    assert_eq!(painted([1, -1], 31.), ([-1, 1], true));
    assert_eq!(painted([1, -1], 1.), ([0, 0], false));
    assert_eq!(painted([-1, 1], 31.), ([1, -1], true));
}

/// A figure on its way north east passes behind a tree on the tile it leaves.
#[test]
fn a_diagonal_walker_passes_behind_the_items_it_leaves() -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = scene(|_, _| {})?;
    let [from, to] = [TileCoord::new(2, 1), TileCoord::new(3, 0)];
    let stride = Stride::walking(to, [1, -1], [-32., 32.], [0; 2]);
    let rat = actor(&scene, stride, to);
    scene.actor_draws.push(rat);
    scene.rebuild_sprites()?;
    let walker = turn(&scene, ACTOR, from)?;
    assert!(turn(&scene, GROUND, from)? < walker);
    assert!(walker < turn(&scene, ITEM, from)?);
    Ok(())
}

/// `MapView::drawFloor`: a tile waits for the tile up and right of it while somebody walks there.
#[test]
fn a_walker_is_painted_before_the_tile_south_west_of_it() -> Result<(), Box<dyn std::error::Error>>
{
    let mut scene = scene(|_, _| {})?;
    let [tile, beside] = [TileCoord::new(3, 0), TileCoord::new(2, 1)];
    let rat = actor(&scene, Stride::standing(tile), tile);
    scene.actor_draws.push(rat);
    scene.rebuild_sprites()?;
    assert!(turn(&scene, ITEM, beside)? < turn(&scene, ACTOR, tile)?);

    scene.actor_draws.clear();
    let rat = actor(&scene, Stride::walking(tile, [1, 0], [0.; 2], [0; 2]), tile);
    scene.actor_draws.push(rat);
    scene.rebuild_sprites()?;
    assert!(turn(&scene, ACTOR, tile)? < turn(&scene, ITEM, beside)?);
    Ok(())
}

/// `Tile::checkForDetachableThing`: a corpse of two tiles lies under who stands north west.
#[test]
fn who_stands_on_a_lying_corpse_is_painted_over_it() -> Result<(), Box<dyn std::error::Error>> {
    for lying in [[0; 2], [1; 2]] {
        let mut scene = scene(|at, tile| {
            if at == (3, 2) {
                tile.lying = lying;
            }
        })?;
        let [corpse, tile] = [TileCoord::new(3, 2), TileCoord::new(2, 1)];
        let rat = actor(&scene, Stride::standing(tile), tile);
        scene.actor_draws.push(rat);
        scene.rebuild_sprites()?;
        let over = turn(&scene, ITEM, corpse)? < turn(&scene, ACTOR, tile)?;
        assert_eq!(over, lying == [1; 2]);
    }
    Ok(())
}
