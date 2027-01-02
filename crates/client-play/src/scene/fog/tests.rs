use super::*;
use crate::map::World;
use crate::play::{PlayView, Pushed};
use oteryn_renderer::TileCoord;
use oteryn_session::ActorPosition;
use oteryn_session::world_map::{
    MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot,
};
use std::num::NonZeroU32;
use std::path::Path;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const GRASS: u16 = 4526;
const WALL: u16 = 1270;
const CENTER: (i32, i32, i16) = (100, 200, 7);

fn tile((x, y, floor): (i32, i32, i16), items: &[u16]) -> MapTile {
    MapTile {
        position: ActorPosition { x, y, floor },
        items: items
            .iter()
            .map(|id| MapItem {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                count: 1,
                sub_type: 0,
                origin: MapOrigin::DisplayOnly,
                appearance_id: *id,
            })
            .collect(),
        more: false,
        ground_speed: 100,
    }
}

fn window(
    (x, y, floor): (i32, i32, i16),
    first_visible_floor: i16,
    tiles: Vec<MapTile>,
) -> WorldMapViewSnapshot {
    WorldMapViewSnapshot {
        header: MapViewHeader {
            origin: ActorPosition { x, y, floor },
            content_generation: [0; 32],
            bundle_digest: [0; 32],
            reset_epoch: 1,
            first_visible_floor,
        },
        tiles,
    }
}

/// What the client keeps of a window with the real pictures.
fn sight(map: &WorldMapViewSnapshot) -> Result<Arc<Sight>, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    World::resolve_from(&root, map, None).map(|world| world.scenery)
}

fn pieces(items: &[u16]) -> Result<Arc<[Piece]>, String> {
    let place = (CENTER.0 + 1, CENTER.1, CENTER.2);
    sight(&window(CENTER, 7, vec![tile(place, items)]))?
        .iter()
        .find(|(at, _)| *at == (place.0, place.1))
        .map(|(_, pieces)| Arc::clone(pieces))
        .ok_or_else(|| format!("nothing is kept of {items:?}"))
}

#[test]
fn only_what_belongs_to_the_place_is_remembered() -> TestResult {
    let ground = pieces(&[GRASS])?;
    assert!(!ground.is_empty(), "the ground");
    let walled = pieces(&[GRASS, WALL])?;
    assert!(walled.len() > ground.len(), "the wall");
    assert!(walled.starts_with(&ground));
    let left_out: [(&str, &[u16]); 6] = [
        ("a field", &[105, 2118, 2122, 2126]),
        ("a magic wall", &[2128, 2129, 10181]),
        ("rush wood", &[2130, 10182]),
        ("blades or spikes", &[2146, 2148, 7232]),
        ("a trap", &[1067, 1080, 12368, 31924, 31925, 31927]),
        ("something to carry", &[2853, 3031]),
    ];
    for (what, ids) in left_out {
        for id in ids {
            assert_eq!(pieces(&[GRASS, *id])?, ground, "{what}: {id}");
            assert_eq!(pieces(&[GRASS, WALL, *id])?, walled, "{what}: {id}");
        }
    }
    // A pitfall can be the ground itself.
    assert!(pieces(&[294])?.is_empty());
    Ok(())
}

#[test]
fn a_floor_under_a_roof_and_tiles_out_of_the_live_area_stay_unknown() -> TestResult {
    let SceneSize { columns, .. } = SceneSize::LIVE;
    let beyond = CENTER.0 + (columns / 2) as i32 + 1;
    let (x, y, floor) = CENTER;
    let seen = sight(&window(
        CENTER,
        6,
        vec![
            tile((x, y, floor), &[GRASS]),
            tile((beyond, y, floor), &[GRASS]),
            // One floor up is drawn one tile up and left.
            tile((x + 1, y + 1, floor - 1), &[GRASS]),
        ],
    ))?;
    let [(at, kept)] = seen.as_slice() else {
        return Err(format!("{seen:?}").into());
    };
    assert_eq!(*at, (x, y));
    assert!(!kept.is_empty());
    assert!(
        kept.iter().all(|piece| piece.floor == floor - 1),
        "{kept:?}"
    );
    Ok(())
}

fn scope(world: u8, channel: u8, character: u8) -> Scope {
    (
        MinimapBinding {
            world: Some([world; 16]),
            channel: Some([channel; 16]),
            generation: [0; 32],
            bundle: [0; 32],
            epoch: 1,
        },
        Some([character; 16]),
    )
}

/// The scenery of some tiles; the sprite tells the pictures apart.
fn known(tiles: &[(i32, i32)], sprite_id: u32) -> Sight {
    tiles
        .iter()
        .map(|place| {
            let piece = Piece {
                floor: 7,
                flat: true,
                cell: DrawCell {
                    sprite_id,
                    cell_x: 0,
                    cell_y: 0,
                    offset_x: 0,
                    offset_y: 0,
                },
            };
            (*place, Arc::from([piece]))
        })
        .collect()
}

fn around(own: (i32, i32)) -> Around {
    Around {
        own,
        floor: 7,
        shown: SceneSize::MAX,
    }
}

/// The sprites in the fog and the tiles they are drawn on, from the own one.
fn drawn(fog: &Fog, own: (i32, i32)) -> Vec<(u32, i32, i32)> {
    let side = CELL_PX as i32;
    fog.around(&around(own))
        .iter()
        .map(|cell| (cell.sprite_id, cell.offset_x / side, cell.offset_y / side))
        .collect()
}

#[test]
fn a_tile_out_of_sight_is_shown_as_it_was_until_it_is_live_again() {
    let mut fog = Fog::default();
    let scope = scope(1, 1, 1);
    let place = (100, 200);
    fog.record(scope.clone(), (100, 200, 7), &known(&[place], 1));
    // In the middle of the live area there is no fog.
    assert!(drawn(&fog, place).is_empty());
    // Ten tiles to the east it is out of sight, and no other window changes it.
    for _ in 0..2 {
        fog.record(scope.clone(), (110, 200, 7), &Sight::new());
        assert_eq!(drawn(&fog, (110, 200)), [(1, -10, 0)]);
    }
    // Back in sight it is what the window shows, and that is remembered from then on.
    fog.record(scope.clone(), (104, 200, 7), &known(&[place], 2));
    assert!(drawn(&fog, (104, 200)).is_empty());
    fog.record(scope.clone(), (110, 200, 7), &Sight::new());
    assert_eq!(drawn(&fog, (110, 200)), [(2, -10, 0)]);
    // A tile that the window shows empty is forgotten.
    fog.record(scope.clone(), (104, 200, 7), &Sight::new());
    fog.record(scope, (110, 200, 7), &Sight::new());
    assert!(drawn(&fog, (110, 200)).is_empty());
}

#[test]
fn the_memory_belongs_to_one_world_channel_and_character_and_keeps_floors_apart() {
    let place = [(90, 200)];
    for other in [scope(2, 1, 1), scope(1, 2, 1), scope(1, 1, 2)] {
        let mut fog = Fog::default();
        fog.record(scope(1, 1, 1), (100, 200, 7), &known(&place, 1));
        assert_eq!(drawn(&fog, (100, 200)).len(), 1);
        // Another floor neither shows nor clears it.
        fog.record(scope(1, 1, 1), (100, 200, 8), &Sight::new());
        let below = Around {
            floor: 8,
            ..around((100, 200))
        };
        assert!(fog.around(&below).is_empty());
        assert_eq!(drawn(&fog, (100, 200)).len(), 1);
        fog.record(other, (100, 200, 7), &Sight::new());
        assert!(fog.tiles.is_empty());
    }
}

#[test]
fn the_memory_has_a_bound_and_gives_up_the_oldest_tiles() {
    let mut fog = Fog::default();
    let SceneSize { columns, rows } = SceneSize::LIVE;
    let live = (columns * rows) as usize;
    let windows = (2 * MAX_TILES / live) as i32;
    for step in 0..windows {
        let center = (step * columns as i32, 200);
        let (left, top) = SceneSize::LIVE.origin(center);
        let tiles: Vec<_> = (0..columns as i32)
            .flat_map(|x| (0..rows as i32).map(move |y| (left + x, top + y)))
            .collect();
        fog.record(scope(1, 1, 1), (center.0, center.1, 7), &known(&tiles, 1));
        assert!(fog.tiles.len() <= MAX_TILES);
        assert!(
            fog.tiles.contains_key(&(7, center.0, center.1)),
            "{step}: the newest tiles are gone"
        );
    }
    assert!(!fog.tiles.contains_key(&(7, 0, 200)));
}

#[test]
fn another_character_or_channel_ends_the_memory_of_the_play_view() -> TestResult {
    let (x, y, floor) = CENTER;
    let map = window(CENTER, 7, vec![tile((x, y, floor), &[GRASS])]);
    let mut view = PlayView::new(TileCoord::new(x, y), floor, &[])?;
    view.set_own_identity([1; 16]);
    let of = |view: &PlayView| {
        let scope = view.scene().cache.fog.scope.as_ref();
        scope.and_then(|(_, character)| *character)
    };
    view.set_live_map(&map)?;
    assert_eq!(of(&view), Some([1; 16]));
    view.apply_pushed(&Pushed {
        scope_changed: true,
        ..Default::default()
    })?;
    assert!(view.scene().cache.fog.scope.is_none());
    view.set_own_identity([2; 16]);
    view.set_live_map(&map)?;
    assert_eq!(of(&view), Some([2; 16]));
    Ok(())
}
