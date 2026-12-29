//! Persistent exploration under the current server window; only the current floor can walk.
use crate::play::feature_local_minimap::state::{Marker, SharedMinimap};
use crate::scene::Scene;
use oteryn_client_ui::minimap::{COLUMNS, HEIGHT, ROWS, TILE_PX, WIDTH, tile_px, view};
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
                self.sprites
                    .push(&view, atlas, TileCoord::new(x, y), BLACK_CELL)?;
            }
        }
        let floor = map.floor;
        // Small pieces of one colour side by side are one quad.
        let mut run: Option<QuadInstance> = None;
        for block in map.blocks() {
            let tile = TileCoord::new(block.tile.0, block.tile.1);
            let uv = if let Some((_, &color)) = cell_tiles(&map.cells, floor, tile, block.span)
                .next()
                .or_else(|| cell_tiles(&self.world.minimap_colors, floor, tile, block.span).next())
            {
                Some(color_uv(color))
            } else {
                cell_tiles(&remembered, floor, tile, block.span)
                    .find(|&(&(floor, x, y), _)| {
                        !self.minimap_origin.is_some_and(|origin| {
                            oteryn_session::world_map::in_window(
                                origin,
                                oteryn_session::ActorPosition { x, y, floor },
                            )
                        })
                    })
                    .map(|(_, &speed)| {
                        memory_uv(atlas, if speed == 0 { [2, 2, 2] } else { [2, 4, 2] })
                    })
            };
            let [left, top, width, height] = block.rect.map(|at| at as f32);
            if let (Some(run), Some(uv)) = (&mut run, uv)
                && width < TILE_PX as f32
                && run.uv == uv
                && run.position == [left - run.size[0], top]
            {
                run.size[0] += width;
                continue;
            }
            if let Some(done) = run.take() {
                self.sprites.push_quad(done)?;
            }
            run = uv.map(|uv| QuadInstance {
                position: [left, top],
                size: [width, height],
                uv,
            });
        }
        if let Some(done) = run {
            self.sprites.push_quad(done)?;
        }
        for mark in &self.minimap_memory.marks {
            if mark.floor == floor
                && let Some(at) = map.whole_icon(mark.x, mark.y)
            {
                self.sprites.push_quad(QuadInstance {
                    position: at.map(|at| at as f32),
                    size: [TILE_PX as f32; 2],
                    uv: memory_uv(atlas, [5, 4, 0]),
                })?;
            }
        }
        if floor == self.minimap_floor && map.zoom <= 1 {
            let creatures: std::collections::BTreeSet<_> = self
                .visible
                .iter()
                .filter(|entity| entity.entity.is_some())
                .map(|entity| (entity.tile.x, entity.tile.y))
                .filter(|&(x, y)| map.whole_icon(x, y).is_some())
                .collect();
            for (x, y) in creatures {
                self.sprites.push_quad(QuadInstance {
                    position: map.pixel(x, y).map(|at| at as f32),
                    size: [tile_px(map.zoom) as f32; 2],
                    uv: atlas.uv_rect(MARKER_CELL)?,
                })?;
            }
        }
        for marker in &map.quest_markers {
            // Capability 451 owns the icon when both delivery paths contain it.
            let personal = map.quest_marks.0.iter().any(|mark| {
                i32::from(mark.x) == marker.x
                    && i32::from(mark.y) == marker.y
                    && i16::from(mark.floor) == marker.floor
            });
            if personal || marker.floor != floor {
                continue;
            }
            let Some([left, top]) = map.whole_icon(marker.x, marker.y) else {
                continue;
            };
            // Cross icon, distinct from a user marker's solid cell.
            for (offset, size) in [([0.0, 1.0], [4.0, 2.0]), ([1.0, 0.0], [2.0, 4.0])] {
                self.sprites.push_quad(QuadInstance {
                    position: [left as f32 + offset[0], top as f32 + offset[1]],
                    size,
                    uv: color_uv(180),
                })?;
            }
        }
        for (marker, [left, top]) in map.projected_markers() {
            let icon = &Marker::ICONS[usize::from(marker.color)];
            let uv = color_uv(icon.palette);
            for (dx, dy) in icon.pixels() {
                let x = left + dx as i32;
                let y = top + dy as i32;
                if (0..WIDTH).contains(&x) && (0..HEIGHT).contains(&y) {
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
            let [left, top] = map.icon_pixel(self.own.x, self.own.y);
            if (0..WIDTH).contains(&left) && (0..HEIGHT).contains(&top) {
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
                    [left - 4, top - 4],
                    12,
                )?;
            }
        }
        Ok(())
    }
}

// Original minimap colours use the builtin palette; no asset bytes enter transfer files.
fn memory_uv(atlas: &oteryn_renderer::AtlasImage, [r, g, b]: [u32; 3]) -> [f32; 4] {
    let palette = u32::from(PALETTE_CELL);
    let columns = atlas.width() / atlas.cell_px();
    let index = r * 36 + g * 6 + b;
    let x = palette % columns * atlas.cell_px() + index % atlas.cell_px();
    let y = palette / columns * atlas.cell_px() + index / atlas.cell_px();
    let u = (x as f32 + 0.5) / atlas.width() as f32;
    let v = (y as f32 + 0.5) / atlas.height() as f32;
    [u, v, u, v]
}

// Query each covered column separately so distant explored rows are never scanned. A far view
// looks at two columns of a piece only, as a scaled picture does.
fn cell_tiles<T>(
    tiles: &std::collections::BTreeMap<(i16, i32, i32), T>,
    floor: i16,
    tile: TileCoord,
    span: i32,
) -> impl Iterator<Item = (&(i16, i32, i32), &T)> {
    (0..span)
        .step_by((span / 2).max(1).unsigned_abs() as usize)
        .filter_map(move |dx| tile.x.checked_add(dx))
        .flat_map(move |x| {
            tiles.range((floor, x, tile.y)..=(floor, x, tile.y.saturating_add(span - 1)))
        })
}
