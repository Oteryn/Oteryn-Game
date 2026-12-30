//! What the client shows of items, looks, floors, lights and effects, from server frames to the
//! drawn pixels.
use super::*;
use std::collections::BTreeSet;

#[path = "batch22_phases.rs"]
mod batch22_phases;
#[path = "batch8_effects.rs"]
mod batch8_effects;
#[path = "batch8_emblems.rs"]
mod batch8_emblems;
#[path = "batch8_floors.rs"]
mod batch8_floors;
#[path = "batch8_items.rs"]
mod batch8_items;
#[path = "batch8_join.rs"]
mod batch8_join;
#[path = "batch8_lights.rs"]
mod batch8_lights;
#[path = "batch8_looks.rs"]
mod batch8_looks;
#[path = "batch8_mount.rs"]
mod batch8_mount;

/// One sprite of a thing and its cells, offset from the tile in unscaled pixels.
#[derive(Clone)]
struct Sprite {
    id: u32,
    cells: Vec<Cell>,
}

/// The cells of `sprite` for a thing that is not displaced.
fn batch8_sprite(sheets: &mut SpriteSheets, id: u32) -> Result<Sprite, Failure> {
    let (width, height) = sheets.layout(id)?.cells();
    let mut cells = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let rgba = sheets.cell_rgba(id, x, y)?;
            if rgba.iter().skip(3).step_by(4).any(|alpha| *alpha != 0) {
                let at = [
                    (x as i32 + 1 - width as i32) * CELL_SIDE,
                    (y as i32 + 1 - height as i32) * CELL_SIDE,
                ];
                cells.push((at, rgba));
            }
        }
    }
    Ok(Sprite { id, cells })
}

/// Every sprite of each of `items` in the order of the asset files. Also makes the client load
/// its artwork for `map`, before the connection, whose silence deadline runs in real time.
fn batch8_sprites(
    items: &'static [u16],
    map: WorldMapViewSnapshot,
) -> Result<Vec<Vec<Sprite>>, Failure> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<_, Failure> {
            crate::map::World::resolve_live_map(&asset_root(), &map)?;
            let (index, mut sheets) = assets()?;
            let mut all = Vec::new();
            for item in items {
                let look = index.get(u32::from(*item)).ok_or("item artwork")?;
                assert_eq!((look.displacement_x, look.displacement_y), (0, 0));
                let sprites = look
                    .sprite_ids
                    .iter()
                    .map(|id| batch8_sprite(&mut sheets, *id))
                    .collect::<Result<Vec<_>, _>>()?;
                all.push(sprites);
            }
            Ok(all)
        })?
        .join()
        .map_err(|_| "item artwork thread panicked")?
}

/// The map around the player with `special` in place of the plain tiles there.
fn batch8_map(special: &[MapTile]) -> WorldMapViewSnapshot {
    let mut map = joined_map(&tile(OWN, &[]));
    for tile in &mut map.tiles {
        if let Some(other) = special.iter().find(|one| one.position == tile.position) {
            tile.clone_from(other);
        }
    }
    map
}

impl Client {
    /// Which of `sprites` are drawn, whole, on the tile at `position`.
    fn batch8_shown(&self, sprites: &[Sprite], position: ActorPosition) -> BTreeSet<u32> {
        let place = TileCoord::new(position.x, position.y);
        let place = self.view.scene().view().tile_to_screen(place);
        let painted: Vec<Cell> = self
            .painted()
            .into_iter()
            .map(|(at, rgba)| (self.unscaled(at, place), rgba))
            .collect();
        sprites
            .iter()
            .filter(|sprite| !sprite.cells.is_empty())
            .filter(|sprite| sprite.cells.iter().all(|cell| painted.contains(cell)))
            .map(|sprite| sprite.id)
            .collect()
    }
}
