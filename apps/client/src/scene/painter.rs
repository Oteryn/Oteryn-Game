//! One floor in the painter order of the reference client (`MapView::drawFloor`, `Tile::draw`,
//! `Creature::updateWalkingTile`).
use super::*;
use oteryn_client_domain::world::{CELL_PX, MapTile};
use oteryn_renderer::QuadInstance;
use std::collections::BTreeSet;
use std::ops::Range;

/// A magic effect in the turn of its tile, or a missile over its whole floor.
#[derive(Clone, Debug)]
pub(crate) struct FloorVisual {
    pub(crate) floor: i16,
    pub(crate) tile: Option<TileCoord>,
    pub(crate) quads: Vec<QuadInstance>,
    pub(crate) alpha: u8,
}

/// The squares behind the sprite of one actor of the own floor.
#[derive(Clone, Debug)]
pub(crate) struct ActorSquares {
    pub(crate) entity: oteryn_session::EntityRef,
    pub(crate) tile: TileCoord,
    pub(crate) squares: Vec<Square>,
}

/// A frame two source pixels thick, `side` source pixels wide and `inset` of them inside the
/// square of the actor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Square {
    pub(crate) inset: i32,
    pub(crate) side: i32,
    /// Palette levels.
    pub(crate) colour: [u8; 3],
}

/// How far an actor is on its step, in source pixels, and the tile that paints it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stride {
    /// From the tile it is on to where it is drawn.
    pub(super) offset: [f32; 2],
    /// The tile in whose turn it is painted, and whose height lifts it.
    pub(super) painted: TileCoord,
    pub(super) walking: bool,
    /// Painted before what stands on the tile: a figure on its way north east or south west
    /// passes behind a tree on the tile it leaves.
    behind: bool,
}

impl Stride {
    pub(super) const fn standing(tile: TileCoord) -> Self {
        Self {
            offset: [0.; 2],
            painted: tile,
            walking: false,
            behind: false,
        }
    }

    /// `step` leads to `tile`; `offset` is what is left of it.
    pub(super) fn walking(
        tile: TileCoord,
        step: [i32; 2],
        offset: [f32; 2],
        displacement: [i32; 2],
    ) -> Self {
        let side = CELL_PX as f32;
        // The tile that holds the lower right pixel of the figure.
        let mut at = [0, 1].map(|axis| {
            ((side - 1. + offset[axis].round() - displacement[axis] as f32) / side)
                .floor()
                .clamp(-1., 1.) as i32
        });
        // The first half north west is in front of the objects on the way, the first half
        // south east behind them.
        let walked = side - offset[0].abs().max(offset[1].abs());
        if walked < side / 2. {
            match step {
                [-1, -1] => at = [0, 0],
                [1, 1] => at = [-1, -1],
                _ => {}
            }
        }
        Self {
            offset,
            painted: TileCoord::new(tile.x.saturating_add(at[0]), tile.y.saturating_add(at[1])),
            walking: true,
            behind: matches!(step, [1, -1] | [-1, 1]) && at != [0, 0],
        }
    }
}

/// The texture coordinates of one palette pixel, in levels of 0 to 5.
pub(crate) fn palette_uv(atlas: &AtlasImage, [r, g, b]: [u8; 3]) -> [f32; 4] {
    let index = u32::from(r) * 36 + u32::from(g) * 6 + u32::from(b);
    let cell = u32::from(oteryn_renderer::world::PALETTE_CELL);
    let columns = atlas.width() / atlas.cell_px();
    let x = (cell % columns) * atlas.cell_px() + index % atlas.cell_px();
    let y = (cell / columns) * atlas.cell_px() + index / atlas.cell_px();
    let u = (x as f32 + 0.5) / atlas.width() as f32;
    let v = (y as f32 + 0.5) / atlas.height() as f32;
    [u, v, u, v]
}

/// One actor of the painted floor.
struct Figure<'a> {
    entity: Option<oteryn_session::EntityRef>,
    tile: TileCoord,
    stride: Stride,
    residual: [f32; 2],
    displacement: [i32; 2],
    draws: &'a [Draw],
    own: bool,
}

struct Floor<'a> {
    scene: &'a Scene,
    atlas: &'a AtlasImage,
    floor: i16,
    own_floor: bool,
    limit: usize,
    figures: Vec<Figure<'a>>,
    /// Tiles whose actors and top items are painted with the corpse lying over them.
    covered: BTreeSet<(i32, i32)>,
    sprites: &'a mut SpriteBatch,
    player: &'a mut Option<Range<usize>>,
}

impl Scene {
    pub(super) fn map_tile(&self, floor: i16, tile: TileCoord) -> Option<&MapTile> {
        let anchor = self.anchor?;
        self.world.floor_tile(
            floor,
            tile.x.wrapping_add(anchor.x),
            tile.y.wrapping_add(anchor.y),
        )
    }

    /// How far the items on a tile lift what stands on it, in source pixels.
    pub(super) fn tile_lift(&self, floor: i16, tile: TileCoord) -> i32 {
        self.map_tile(floor, tile).map_or(0, |tile| tile.elevation)
    }

    /// The camera slides the map under the player, so the player is off its tile the other way.
    pub(super) fn own_stride(&self) -> Stride {
        if self.scroll == [0.; 2] {
            return Stride::standing(self.own);
        }
        let scale = self.view.tile_px() as f32 / CELL_PX as f32;
        let step = self
            .scroll
            .map(|v| if v == 0. { 0 } else { v.signum() as i32 });
        let offset = self.scroll.map(|v| -v / scale);
        Stride::walking(self.own, step, offset, self.own_anchor)
    }

    /// Paints one floor and notes the quads of the player's own outfit.
    pub(super) fn paint_floor(
        &self,
        floor: i16,
        limit: usize,
        sprites: &mut SpriteBatch,
        player: &mut Option<Range<usize>>,
    ) -> Result<(), BatchError> {
        let own_floor = floor == self.world.center().2;
        let mut figures: Vec<_> = self
            .actor_draws
            .iter()
            .filter(|actor| actor.floor == floor && !actor.dead)
            .map(|actor| Figure {
                entity: Some(actor.entity),
                tile: actor.tile,
                stride: actor.stride,
                residual: actor.residual,
                displacement: actor.displacement,
                draws: &actor.draws,
                own: false,
            })
            .collect();
        if own_floor {
            figures.push(Figure {
                entity: None,
                tile: self.own,
                stride: self.own_stride(),
                residual: [0.; 2],
                displacement: [0; 2],
                draws: self
                    .own_draws
                    .as_deref()
                    .unwrap_or_else(|| self.world.player(self.facing)),
                own: true,
            });
        }
        Floor {
            scene: self,
            atlas: self.atlas(),
            floor,
            own_floor,
            limit,
            figures,
            covered: BTreeSet::new(),
            sprites,
            player,
        }
        .paint()
    }
}

impl Floor<'_> {
    fn paint(mut self) -> Result<(), BatchError> {
        let scene = self.scene;
        let origin = scene.view.origin();
        let scroll = scene.scroll.map(|v| v / scene.view.tile_px() as f32);
        let tiles: Vec<_> = scan_tiles((origin.x, origin.y), scroll)
            .map(|(x, y)| TileCoord::new(x, y))
            .collect();
        for &tile in &tiles {
            if let Some(map) = scene.map_tile(self.floor, tile) {
                for draw in map.under.iter().take(map.flat) {
                    self.push(tile, *draw, 0, [0.; 2])?;
                }
            }
            for [x, y] in self.under_corpse(tile) {
                self.covered.insert((x, y));
            }
        }
        let walkers: BTreeSet<_> = self
            .figures
            .iter()
            .filter(|figure| figure.stride.walking)
            .map(|figure| (figure.stride.painted.x, figure.stride.painted.y))
            .collect();
        // A tile waits for the one up and right of it while somebody walks there, so that
        // figure is not painted over the objects south west of it.
        let mut waiting = Vec::new();
        for tile in tiles {
            waiting.push(tile);
            if !walkers.contains(&(tile.x.saturating_add(1), tile.y.saturating_sub(1))) {
                for tile in waiting.drain(..).rev() {
                    self.tile(tile)?;
                }
            }
        }
        for tile in waiting.into_iter().rev() {
            self.tile(tile)?;
        }
        for visual in &scene.floor_visuals {
            if visual.floor == self.floor && visual.tile.is_none() {
                self.visual(visual)?;
            }
        }
        Ok(())
    }

    /// The tiles north west of `tile` that a corpse on it covers.
    fn under_corpse(&self, tile: TileCoord) -> Vec<[i32; 2]> {
        let map = self
            .scene
            .map_tile(self.floor, tile)
            .map_or([0; 2], |map| map.lying);
        let [west, north] = self
            .scene
            .lying
            .iter()
            .filter(|(at, _)| at.floor == self.floor && (at.x, at.y) == (tile.x, tile.y))
            .fold(map, |size, (_, lying)| {
                [size[0].max(lying[0]), size[1].max(lying[1])]
            });
        (-west..=0)
            .flat_map(|x| (-north..=0).map(move |y| [x, y]))
            .filter(|at| *at != [0, 0])
            .map(|[x, y]| [tile.x.saturating_add(x), tile.y.saturating_add(y)])
            .collect()
    }

    fn tile(&mut self, tile: TileCoord) -> Result<(), BatchError> {
        let map = self.scene.map_tile(self.floor, tile);
        let under = map.map(|map| map.under.as_slice()).unwrap_or_default();
        let [flat, ground] = map.map_or([0; 2], |map| {
            let flat = map.flat.min(under.len());
            [flat, map.ground.clamp(flat, under.len())]
        });
        for draw in &under[flat..ground] {
            self.push(tile, *draw, 0, [0.; 2])?;
        }
        self.figures(tile, |stride| stride.behind)?;
        for draw in &under[ground..] {
            self.push(tile, *draw, 0, [0.; 2])?;
        }
        self.objects(tile, map.map_or(0, |map| map.elevation))?;
        for [x, y] in self.under_corpse(tile) {
            self.figures_and_top(TileCoord::new(x, y))?;
        }
        if !self.covered.contains(&(tile.x, tile.y)) {
            self.figures_and_top(tile)?;
        }
        Ok(())
    }

    fn figures_and_top(&mut self, tile: TileCoord) -> Result<(), BatchError> {
        self.loose_squares(tile)?;
        self.figures(tile, |stride| !stride.walking)?;
        self.figures(tile, |stride| stride.walking && !stride.behind)?;
        let scene = self.scene;
        for visual in &scene.floor_visuals {
            if visual.floor == self.floor && visual.tile == Some(tile) {
                self.visual(visual)?;
            }
        }
        if let Some(map) = scene.map_tile(self.floor, tile) {
            for draw in &map.over {
                self.push(tile, *draw, 0, [0.; 2])?;
            }
        }
        Ok(())
    }

    /// Markers and the items the server reports as entities.
    fn objects(&mut self, tile: TileCoord, lift: i32) -> Result<(), BatchError> {
        let scene = self.scene;
        let floor = self.floor;
        let has_actor = scene
            .actor_draws
            .iter()
            .any(|actor| actor.floor == floor && actor.tile == tile);
        let here = |position: &oteryn_session::ActorPosition| {
            position.floor == floor && (position.x, position.y) == (tile.x, tile.y)
        };
        // Object markers remain below actors. Entity fallback glyphs are replaced.
        let marker = self.own_floor
            && scene.visible.iter().any(|v| {
                v.tile == tile
                    && ((v.kind == TargetKind::Object
                        && !v.item.is_some_and(|item| {
                            scene.object_draws.iter().any(|(position, reference, _)| {
                                here(position) && *reference == item.definition()
                            })
                        })
                        && (v.glyph || v.item.is_none()))
                        || (v.glyph && v.kind != TargetKind::Object && !has_actor))
            });
        if marker {
            let draw = Draw {
                cell: MARKER_CELL,
                offset: [0, 0],
            };
            self.push(tile, draw, lift, [0.; 2])?;
        }
        for (position, _, draws) in &scene.object_draws {
            if here(position) {
                for draw in draws {
                    self.push(tile, *draw, lift, [0.; 2])?;
                }
            }
        }
        Ok(())
    }

    fn figures(
        &mut self,
        tile: TileCoord,
        turn: impl Fn(&Stride) -> bool,
    ) -> Result<(), BatchError> {
        for index in 0..self.figures.len() {
            let figure = &self.figures[index];
            if figure.stride.painted != tile || !turn(&figure.stride) {
                continue;
            }
            let lift = self.scene.tile_lift(self.floor, tile);
            let (at, residual, own) = (figure.tile, figure.residual, figure.own);
            let (entity, draws) = (figure.entity, figure.draws);
            let corner = [0, 1]
                .map(|axis| figure.stride.offset[axis] - (figure.displacement[axis] + lift) as f32);
            let scene = self.scene;
            for marked in &scene.actor_squares {
                if Some(marked.entity) == entity {
                    self.squares(at, corner, &marked.squares)?;
                }
            }
            let start = self.sprites.len();
            for draw in draws {
                self.push(at, *draw, lift, residual)?;
            }
            if own && self.sprites.len() > start {
                *self.player = Some(start..self.sprites.len());
            }
        }
        Ok(())
    }

    /// The squares of an actor whose outfit the server has not sent.
    fn loose_squares(&mut self, tile: TileCoord) -> Result<(), BatchError> {
        let scene = self.scene;
        if self.own_floor {
            for marked in &scene.actor_squares {
                if marked.tile == tile
                    && !scene
                        .actor_draws
                        .iter()
                        .any(|actor| actor.entity == marked.entity)
                {
                    self.squares(tile, [0.; 2], &marked.squares)?;
                }
            }
        }
        Ok(())
    }

    fn squares(
        &mut self,
        tile: TileCoord,
        corner: [f32; 2],
        squares: &[Square],
    ) -> Result<(), BatchError> {
        let scale = self.scene.view.tile_px() as f32 / CELL_PX as f32;
        let [x, y] = self.scene.view.tile_to_screen(tile);
        let edge = (2. * scale).max(1.);
        for square in squares {
            let uv = palette_uv(self.atlas, square.colour);
            let inset = square.inset as f32;
            let side = square.side as f32 * scale;
            let [x, y] = [
                x + (corner[0] + inset) * scale,
                y + (corner[1] + inset) * scale,
            ];
            for (position, size) in [
                ([x, y], [side, edge]),
                ([x, y + side - edge], [side, edge]),
                ([x, y], [edge, side]),
                ([x + side - edge, y], [edge, side]),
            ] {
                self.quad(QuadInstance { position, size, uv })?;
            }
        }
        Ok(())
    }

    fn visual(&mut self, visual: &FloorVisual) -> Result<(), BatchError> {
        let start = self.sprites.len();
        for quad in &visual.quads {
            self.quad(*quad)?;
        }
        let drawn = start..self.sprites.len();
        self.sprites.lighting.set_opacity(drawn, visual.alpha)
    }

    fn push(
        &mut self,
        tile: TileCoord,
        draw: Draw,
        lift: i32,
        residual: [f32; 2],
    ) -> Result<(), BatchError> {
        let scene = self.scene;
        let side = scene.view.tile_px() as f32;
        let scale = side / CELL_PX as f32;
        let [x, y] = scene.view.tile_to_screen(tile);
        let position = [
            x + ((draw.offset[0] - lift) as f32 + residual[0]) * scale,
            y + ((draw.offset[1] - lift) as f32 + residual[1]) * scale,
        ];
        let (width, height) = scene.view.viewport_px();
        let seen = position[0] + side > -side - scene.scroll[0].max(0.)
            && position[1] + side > -side - scene.scroll[1].max(0.)
            && position[0] < width as f32 + side - scene.scroll[0].min(0.)
            && position[1] < height as f32 + side - scene.scroll[1].min(0.);
        if !seen {
            return Ok(());
        }
        self.quad(QuadInstance {
            position,
            size: [side; 2],
            uv: self.atlas.uv_rect(draw.cell)?,
        })
    }

    fn quad(&mut self, quad: QuadInstance) -> Result<(), BatchError> {
        if self.sprites.len() < self.limit {
            self.sprites.push_quad(quad)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
