//! Persistent exploration under the current server window; only the current floor can walk.
use crate::play::feature_local_minimap::state::{Marker, SharedMinimap};
use crate::scene::Scene;
use oteryn_client_ui::minimap::{COLUMNS, ROWS, TILE_PX, view};
use oteryn_renderer::world::{BLACK_CELL, MARKER_CELL, PALETTE_CELL, TARGET_CELL};
use oteryn_renderer::{BatchError, QuadInstance, TileCoord, TileView};

impl Scene {
    pub(crate) fn set_minimap(
        &mut self,
        enabled: bool,
        state: SharedMinimap,
        floor: i16,
    ) -> Result<(), BatchError> {
        self.minimap = enabled;
        state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .follow(self.own.x, self.own.y, floor);
        self.minimap_state = Some(state);
        self.minimap_floor = floor;
        self.rebuild_sprites()
    }
    pub(crate) fn draw_minimap(&mut self) -> Result<(), BatchError> {
        let view = view()?;
        let Some(shared) = self.minimap_state.clone() else {
            return Ok(());
        };
        let map = shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // UVs are fractions of the atlas that is drawn: names, outfits and icons enlarge it.
        let atlas = self
            .lit_atlas
            .as_ref()
            .or(self.presentation_atlas.as_deref())
            .unwrap_or_else(|| self.world.atlas());
        let palette = atlas.uv_rect(PALETTE_CELL)?;
        let color_uv = |index: u8| {
            let px = atlas.cell_px();
            let u = palette[0] + ((u32::from(index) % px) as f32 + 0.5) / atlas.width() as f32;
            let v = palette[1] + ((u32::from(index) / px) as f32 + 0.5) / atlas.height() as f32;
            [u, v, u, v]
        };
        let remembered: std::collections::BTreeMap<_, _> = self
            .minimap_memory
            .tiles
            .iter()
            .map(|&(x, y, floor, speed)| ((floor, x, y), speed))
            .collect();
        for y in 0..ROWS as i32 {
            for x in 0..COLUMNS as i32 {
                let cell = TileCoord::new(x, y);
                self.sprites.push(&view, atlas, cell, BLACK_CELL)?;
                let Some((tx, ty, floor)) = map.position(x, y) else {
                    continue;
                };
                let tile = TileCoord::new(tx, ty);
                if let Some((_, &color)) = cell_tiles(&map.cells, floor, tile, map.zoom)
                    .next()
                    .or_else(|| {
                        cell_tiles(&self.world.minimap_colors, floor, tile, map.zoom).next()
                    })
                {
                    self.sprites.push_quad(QuadInstance {
                        position: view.tile_to_screen(cell),
                        size: [TILE_PX as f32; 2],
                        uv: color_uv(color),
                    })?;
                } else if let Some((_, &speed)) = cell_tiles(&remembered, floor, tile, map.zoom)
                    .find(|&(&(floor, x, y), _)| {
                        !self.minimap_origin.is_some_and(|origin| {
                            oteryn_session::world_map::in_window(
                                origin,
                                oteryn_session::ActorPosition { x, y, floor },
                            )
                        })
                    })
                {
                    memory_pixel(
                        &mut self.sprites,
                        &view,
                        atlas,
                        cell,
                        if speed == 0 { [2, 2, 2] } else { [2, 4, 2] },
                    )?;
                }
                if self.minimap_memory.marks.iter().any(|mark| {
                    mark.floor == floor
                        && (0..map.zoom).contains(&mark.x.saturating_sub(tx))
                        && (0..map.zoom).contains(&mark.y.saturating_sub(ty))
                }) {
                    memory_pixel(&mut self.sprites, &view, atlas, cell, [5, 4, 0])?;
                }
                if floor == self.minimap_floor
                    && map.zoom == 1
                    && self
                        .visible
                        .iter()
                        .any(|entity| entity.tile == tile && entity.entity.is_some())
                {
                    self.sprites.push(&view, atlas, cell, MARKER_CELL)?;
                }
                if map.quest_markers.iter().any(|m| {
                    // Capability 451 owns the icon when both delivery paths contain it.
                    !map.quest_marks.0.iter().any(|mark| {
                        i32::from(mark.x) == m.x
                            && i32::from(mark.y) == m.y
                            && i16::from(mark.floor) == m.floor
                    }) && m.floor == floor
                        && (0..map.zoom).contains(&m.x.saturating_sub(tx))
                        && (0..map.zoom).contains(&m.y.saturating_sub(ty))
                }) {
                    let at = view.tile_to_screen(cell);
                    // Cross icon, distinct from a user marker's solid cell.
                    for (offset, size) in [([0.0, 1.0], [4.0, 2.0]), ([1.0, 0.0], [2.0, 4.0])] {
                        self.sprites.push_quad(QuadInstance {
                            position: [at[0] + offset[0], at[1] + offset[1]],
                            size,
                            uv: color_uv(180),
                        })?;
                    }
                }
            }
        }
        let (width, height) = view.viewport_px();
        for (marker, [left, top]) in map.projected_markers() {
            let icon = &Marker::ICONS[usize::from(marker.color)];
            let uv = color_uv(icon.palette);
            for (dx, dy) in icon.pixels() {
                let x = left + dx as i32;
                let y = top + dy as i32;
                if (0..width as i32).contains(&x) && (0..height as i32).contains(&y) {
                    self.sprites.push_quad(QuadInstance {
                        position: [x as f32, y as f32],
                        size: [1.; 2],
                        uv,
                    })?;
                }
            }
        }
        self.draw_personal_map_marks(&map)?;
        if map.floor == self.minimap_floor {
            let cell = TileCoord::new(
                self.own.x.saturating_sub(map.x).div_euclid(map.zoom) + 15,
                self.own.y.saturating_sub(map.y).div_euclid(map.zoom) + 12,
            );
            if view.contains(cell) {
                let marker = TileView::new(TileCoord::new(0, 0), 12, COLUMNS, ROWS)?;
                let atlas = self
                    .lit_atlas
                    .as_ref()
                    .or(self.presentation_atlas.as_deref())
                    .unwrap_or_else(|| self.world.atlas());
                self.sprites.push_offset(
                    &marker,
                    atlas,
                    TileCoord::new(0, 0),
                    TARGET_CELL,
                    [cell.x * TILE_PX as i32 - 4, cell.y * TILE_PX as i32 - 4],
                    12,
                )?;
            }
        }
        Ok(())
    }
}

// Original minimap colours use the builtin palette; no asset bytes enter transfer files.
fn memory_pixel(
    batch: &mut oteryn_renderer::SpriteBatch,
    view: &TileView,
    atlas: &oteryn_renderer::AtlasImage,
    cell: TileCoord,
    [r, g, b]: [u32; 3],
) -> Result<(), BatchError> {
    let palette = u32::from(oteryn_renderer::world::PALETTE_CELL);
    let columns = atlas.width() / atlas.cell_px();
    let index = r * 36 + g * 6 + b;
    let x = palette % columns * atlas.cell_px() + index % atlas.cell_px();
    let y = palette / columns * atlas.cell_px() + index / atlas.cell_px();
    let u = (x as f32 + 0.5) / atlas.width() as f32;
    let v = (y as f32 + 0.5) / atlas.height() as f32;
    batch.push_quad(oteryn_renderer::QuadInstance {
        position: view.tile_to_screen(cell),
        size: [view.tile_px() as f32; 2],
        uv: [u, v, u, v],
    })
}

// Query each covered column separately so distant explored rows are never scanned.
fn cell_tiles<T>(
    tiles: &std::collections::BTreeMap<(i16, i32, i32), T>,
    floor: i16,
    tile: TileCoord,
    zoom: i32,
) -> impl Iterator<Item = (&(i16, i32, i32), &T)> {
    (0..zoom)
        .filter_map(move |dx| tile.x.checked_add(dx))
        .flat_map(move |x| {
            tiles.range((floor, x, tile.y)..=(floor, x, tile.y.saturating_add(zoom - 1)))
        })
}
