//! What the player remembers of the tiles beyond the ones that the server keeps current. Only
//! scenery enters this memory: nothing that moves, burns, snaps shut or harms.
use crate::map::Draw;
use crate::play::MinimapBinding;
use oteryn_client_assets::{Appearance, DrawCell};
use oteryn_client_domain::world::CELL_PX;
use oteryn_client_simulation::scene::SceneSize;
use oteryn_renderer::MAX_BATCH_QUADS;
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// Tiles held at once; the older half goes when there are more.
const MAX_TILES: usize = 16_384;
/// A picture reaches so many tiles up and left of its own, and the map slides with a step.
const REACH: i32 = 4;
/// So many rows at the edge of the live area may reach out of it.
const EDGE: i32 = 2;
/// Traps that their flags do not tell from borders, walls and holes: pitfalls, snares on the
/// ground and the magic wolf trap.
const TRAPS: [u32; 10] = [
    294, 1067, 1080, 12368, 21971, 21972, 31924, 31925, 31927, 33709,
];

/// Whether an item belongs to the place for good. When its flags leave a doubt it does not:
/// fields, magic walls and most traps lie among the common items or move.
pub(crate) fn is_scenery(item: &Appearance) -> bool {
    if !item.unmoveable
        || item.pickupable
        || item.fluid
        || item.timed
        || item.lying
        || TRAPS.contains(&item.id)
    {
        return false;
    }
    if item.ground {
        return true;
    }
    item.phases <= 1
        && if item.ground_border {
            !item.usable && item.light.is_none()
        } else if item.on_bottom {
            true
        } else if item.on_top {
            item.light.is_none()
        } else {
            item.unpassable
        }
}

/// One sprite cell of the scenery on a tile, lifted by the scenery below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub floor: i16,
    /// A ground or a border of one cell, painted before everything else on its floor.
    pub flat: bool,
    pub cell: DrawCell,
}

/// The scenery of the live area by its place on the own floor.
pub(crate) type Sight = Vec<((i32, i32), Arc<[Piece]>)>;

/// The place that the memory belongs to, and the character it belongs to.
pub(crate) type Scope = (MinimapBinding, Option<[u8; 16]>);

/// What the fog shows: the own position, and how many tiles there are in all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Around {
    pub own: (i32, i32),
    pub floor: i16,
    pub shown: SceneSize,
}

/// By the floor of the player and the place on it: the window that showed the tile last, and its
/// scenery.
type Tiles = HashMap<(i16, i32, i32), (u64, Arc<[Piece]>)>;

#[derive(Clone, Default)]
pub(crate) struct Fog {
    scope: Option<Scope>,
    tiles: Arc<Tiles>,
    /// The map windows so far.
    windows: u64,
    drawn_at: Option<(Around, u64)>,
    /// The pictures in the fog, in source pixels from the own tile, in painter order.
    drawn: Arc<[Draw]>,
}

impl Fog {
    pub(crate) fn forget(&mut self) {
        self.scope = None;
        self.tiles = Arc::default();
        self.clear();
    }

    /// Takes over what the live area around `center` shows now.
    pub(crate) fn record(
        &mut self,
        scope: Scope,
        (x, y, floor): (i32, i32, i16),
        sight: &[((i32, i32), Arc<[Piece]>)],
    ) {
        if self.scope.as_ref() != Some(&scope) {
            self.forget();
            self.scope = Some(scope);
        }
        self.windows += 1;
        let tiles = Arc::make_mut(&mut self.tiles);
        let SceneSize { columns, rows } = SceneSize::LIVE;
        let (left, top) = SceneSize::LIVE.origin((x, y));
        for row in 0..rows as i32 {
            for column in 0..columns as i32 {
                tiles.remove(&(floor, left.saturating_add(column), top.saturating_add(row)));
            }
        }
        for ((x, y), pieces) in sight {
            tiles.insert((floor, *x, *y), (self.windows, Arc::clone(pieces)));
        }
        if tiles.len() > MAX_TILES {
            let mut ages: Vec<_> = tiles.values().map(|(window, _)| *window).collect();
            ages.sort_unstable();
            let middle = ages.get(ages.len() / 2).copied().unwrap_or_default();
            tiles.retain(|_, (window, _)| *window > middle);
        }
    }

    /// Whether [`Self::drawn`] is what it has to be.
    pub(super) fn follows(&self, around: &Around) -> bool {
        self.drawn_at == Some((*around, self.windows))
    }

    /// The remembered cells around the live area in painter order, from the own tile.
    pub(super) fn around(&self, around: &Around) -> Vec<DrawCell> {
        let half = |tiles: u32| (tiles / 2) as i32;
        let SceneSize { columns, rows } = around.shown;
        let [columns, rows] = [half(columns) + REACH, half(rows) + REACH];
        let inner = [
            half(SceneSize::LIVE.columns) - EDGE,
            half(SceneSize::LIVE.rows) - EDGE,
        ];
        let mut cells = Vec::new();
        for dy in -rows..=rows {
            for dx in -columns..=columns {
                if dx.abs() <= inner[0] && dy.abs() <= inner[1] {
                    continue;
                }
                let (Some(x), Some(y)) =
                    (around.own.0.checked_add(dx), around.own.1.checked_add(dy))
                else {
                    continue;
                };
                let Some((_, pieces)) = self.tiles.get(&(around.floor, x, y)) else {
                    continue;
                };
                cells.extend(pieces.iter().map(|piece| {
                    let order = (Reverse(piece.floor), !piece.flat, dx + dy, dx);
                    let cell = DrawCell {
                        offset_x: dx * CELL_PX as i32 + piece.cell.offset_x,
                        offset_y: dy * CELL_PX as i32 + piece.cell.offset_y,
                        ..piece.cell
                    };
                    (order, cell)
                }));
            }
        }
        cells.sort_by_key(|(order, _)| *order);
        cells.truncate(MAX_BATCH_QUADS);
        cells.into_iter().map(|(_, cell)| cell).collect()
    }

    pub(super) fn show(&mut self, around: Around, draws: Vec<Draw>) {
        self.drawn_at = Some((around, self.windows));
        self.drawn = draws.into();
    }

    /// Without pictures until [`Self::show`].
    pub(super) fn clear(&mut self) {
        if self.drawn_at.take().is_some() {
            self.drawn = Arc::default();
        }
    }

    pub(super) const fn drawn(&self) -> &Arc<[Draw]> {
        &self.drawn
    }

    /// Without the pictures whose cells went to other sprites.
    pub(super) fn forget_cells(&mut self, gone: &BTreeSet<u16>) {
        if self.drawn.iter().any(|draw| gone.contains(&draw.cell)) {
            self.clear();
        }
    }
}

#[cfg(test)]
mod tests;
