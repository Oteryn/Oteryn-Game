//! The thing that lights up under the pointer (`Tile::checkForDetachableThing`).
use super::Scene;
use crate::map::{Draw, MARKER_CELL};
use oteryn_client_domain::world::CELL_PX;
use oteryn_renderer::{AtlasImage, TileCoord};

/// What lights up, and where its tile starts in the map, lifted and moved with it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Hovered {
    pub(crate) corner: [f32; 2],
    /// The player stays in place while the map slides.
    pub(crate) own: bool,
    pub(crate) draws: Vec<Draw>,
}

impl Scene {
    pub(crate) fn hovered(&self, tile: TileCoord) -> Option<Hovered> {
        let floor = self.world.center().2;
        let zoom = self.view.tile_px() as f32 / CELL_PX as f32;
        let [x, y] = self.view.tile_to_screen(tile);
        let place = |lift: i32, moved: [f32; 2], own: bool, draws: &[Draw]| {
            (!draws.is_empty()).then(|| Hovered {
                corner: [
                    x + (moved[0] - lift as f32) * zoom,
                    y + (moved[1] - lift as f32) * zoom,
                ],
                own,
                draws: draws.to_vec(),
            })
        };
        let marker = [Draw {
            cell: MARKER_CELL,
            offset: [0, 0],
        }];
        let here = |actor: &&super::ActorDraw| actor.floor == floor && actor.tile == tile;
        let mut actors = self.actor_draws.iter().rev().filter(here);
        if let Some(actor) = actors.clone().find(|actor| !actor.dead) {
            let lift = self.tile_lift(floor, actor.stride.painted);
            return place(lift, actor.residual, false, &actor.draws);
        }
        let lift = self.tile_lift(floor, tile);
        let glyph = |kind| {
            self.visible
                .iter()
                .any(|v| v.tile == tile && v.glyph && v.kind == kind)
        };
        if actors.next().is_none() && glyph(super::TargetKind::Entity) {
            return place(lift, [0.; 2], false, &marker);
        }
        if tile == self.own {
            let lift = self.tile_lift(floor, self.own_stride().painted);
            let draws = self
                .own_draws
                .as_deref()
                .unwrap_or_else(|| self.world.player(self.facing));
            return place(lift, [0.; 2], true, draws);
        }
        let object = self.object_draws.iter().rev().find(|(position, ..)| {
            position.floor == floor && (position.x, position.y) == (tile.x, tile.y)
        });
        if let Some((_, _, draws)) = object {
            return place(lift, [0.; 2], false, draws);
        }
        if glyph(super::TargetKind::Object) {
            return place(lift, [0.; 2], false, &marker);
        }
        place(0, [0.; 2], false, &self.map_tile(floor, tile)?.hovered)
    }
}

/// The shape of some draws in white.
#[derive(Debug, PartialEq)]
pub(crate) struct Silhouette {
    /// The upper left corner, in source pixels from the corner of the tile.
    pub(crate) corner: [i32; 2],
    pub(crate) size: [u32; 2],
    pub(crate) rgba: Vec<u8>,
}

/// A thing wider or higher than this is left as it is.
const LARGEST_PX: i32 = 256;

pub(crate) fn silhouette(atlas: &AtlasImage, draws: &[Draw]) -> Option<Silhouette> {
    let cell = CELL_PX as i32;
    let edge = |axis: usize| {
        let at = draws.iter().map(move |draw| draw.offset[axis]);
        let low = at.clone().min()?;
        let size = at.max()?.checked_add(cell)?.checked_sub(low)?;
        (size <= LARGEST_PX).then_some((low, size as usize))
    };
    let ((left, width), (top, height)) = (edge(0)?, edge(1)?);
    let mut rgba = [255, 255, 255, 0].repeat(width * height);
    let columns = atlas.width() / atlas.cell_px();
    let cell = CELL_PX as usize;
    for draw in draws {
        if atlas.cell_px() != CELL_PX || u32::from(draw.cell) >= atlas.cell_count() {
            continue;
        }
        let (column, row) = (
            u32::from(draw.cell) % columns,
            u32::from(draw.cell) / columns,
        );
        let source = [column, row].map(|at| (at * CELL_PX) as usize);
        let target = [draw.offset[0] - left, draw.offset[1] - top].map(|at| at as usize);
        for y in 0..cell {
            for x in 0..cell {
                let from = ((source[1] + y) * atlas.width() as usize + source[0] + x) * 4 + 3;
                let to = ((target[1] + y) * width + target[0] + x) * 4 + 3;
                if let (Some(from), Some(to)) = (atlas.rgba().get(from), rgba.get_mut(to)) {
                    *to = (*to).max(*from);
                }
            }
        }
    }
    Some(Silhouette {
        corner: [left, top],
        size: [width as u32, height as u32],
        rgba,
    })
}

#[cfg(test)]
mod tests;
