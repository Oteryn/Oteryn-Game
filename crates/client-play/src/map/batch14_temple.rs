//! The temple out of the packaged asset files: nothing the map puts there is missing.
use super::*;
use oteryn_client_assets::world::{REGION_TILES, palette_entry, read_placement_index};

/// The tiles to each side of the player that the 15 by 11 view and its border show.
const ACROSS: i32 = 9;
const DOWN: i32 = 7;

/// How many visible items lie on each tile around the start, straight from the map files.
/// The items inside a container are not drawn on the map.
fn placed() -> Result<BTreeMap<(i32, i32), Vec<u32>>, String> {
    let root = repo();
    let index = read_placement_index(&root)?;
    let window = (
        START.0 - ACROSS,
        START.0 + ACROSS,
        START.1 - DOWN,
        START.1 + DOWN,
    );
    let mut tiles = BTreeMap::new();
    for rx in window.0 / REGION_TILES..=window.1 / REGION_TILES {
        for ry in window.2 / REGION_TILES..=window.3 / REGION_TILES {
            let name = format!("region-z{START_FLOOR:02}-x{rx:03}-y{ry:03}.b3");
            let data = std::fs::read(root.join("content/world/placements").join(&name))
                .map_err(|error| format!("{name}: {error}"))?;
            let mut budget = Budget {
                tiles: 1 << 16,
                entries: 1 << 20,
            };
            for tile in decode_region(&data, (START_FLOOR, rx, ry), window, &mut budget)? {
                let at = (i32::from(tile.x), i32::from(tile.y));
                if (window.0..=window.1).contains(&at.0) && (window.2..=window.3).contains(&at.1) {
                    let items = tile
                        .items
                        .iter()
                        .filter(|item| item.depth == 0)
                        .map(|item| {
                            palette_entry(&index.palette, item.palette, &name)
                                .map(|entry| entry.source_item_id)
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    tiles.insert(at, items);
                }
            }
        }
    }
    Ok(tiles)
}

/// Whether the atlas cell has a pixel that covers what is below it.
fn has_solid_pixel(atlas: &AtlasImage, cell: u16) -> bool {
    let side = atlas.cell_px() as usize;
    let width = atlas.width() as usize;
    let columns = width / side;
    let cell = usize::from(cell);
    let (left, top) = (cell % columns * side, cell / columns * side);
    (top..top + side).any(|y| {
        let from = (y * width + left) * 4;
        atlas.rgba()[from..from + side * 4]
            .iter()
            .skip(3)
            .step_by(4)
            .any(|alpha| *alpha == 255)
    })
}

#[test]
fn every_item_in_view_of_the_temple_is_drawn_from_the_asset_files() -> Result<(), String> {
    let placed = placed()?;
    let view = (2 * ACROSS + 1) * (2 * DOWN + 1);
    assert_eq!(placed.len(), view as usize, "the map covers the view");

    let world = World::load(&repo())?;
    for ((x, y), items) in placed {
        let tile = world
            .tile(x, y)
            .ok_or_else(|| format!("no tile at {x}, {y}"))?;
        let cells: Vec<u16> = tile
            .under
            .iter()
            .chain(&tile.over)
            .map(|draw| draw.cell)
            .collect();
        // Each item is at least one cell. One the asset files do not know draws nothing.
        assert!(
            cells.len() >= items.len(),
            "{} cells for the items {items:?} at {x}, {y}",
            cells.len()
        );
        assert!(
            cells.iter().all(|cell| usize::from(*cell) >= BUILTIN_CELLS),
            "a built-in cell stands in for one of the items {items:?} at {x}, {y}"
        );
        assert!(
            cells
                .iter()
                .any(|cell| has_solid_pixel(world.atlas(), *cell)),
            "nothing to see of the items {items:?} at {x}, {y}"
        );
    }
    Ok(())
}
