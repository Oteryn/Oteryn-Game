//! The atlas of a session: sprites get a cell once and keep it while anything shows them.
//!
//! A new map window only adds the sprites it shows for the first time. The texture keeps its
//! width and doubles its height, so a cell stays where it is. Every change has a revision
//! number, so a reader learns which cells to copy without comparing pixels.
use super::AtlasImage;
use super::weather::{tint, weather_atlas};
use crate::world::{ATLAS_COLUMNS, BLACK_CELL, MAX_CELLS};
use oteryn_client_domain::world::{CELL_PX, DrawCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A cell of a sprite: the sprite and the column and row in it.
pub type SpriteKey = (u32, u32, u32);

const CELL: usize = CELL_PX as usize;
const LINE_BYTES: usize = CELL * 4;
const CELL_BYTES: usize = LINE_BYTES * CELL;
/// Rows of the first texture: room for a crowded screen, so that it seldom grows.
const FIRST_ROWS: usize = 16;
/// Never given up: builtin cells and cells that somebody keeps by number.
const KEPT: u64 = u64::MAX;
/// The stamp of a free cell; passes count from 1.
const FREE: u64 = 0;
/// A cell is not given up in this many passes after its last use: between two frames there can
/// be more than one pass, and pictures of the interface are looked up only once in a frame.
const GRACE: u64 = 8;

/// One counter for all stores, so a revision of one store never looks like one of another.
static REVISION: AtomicU64 = AtomicU64::new(1);

fn next_revision() -> u64 {
    REVISION.fetch_add(1, Ordering::Relaxed)
}

/// Why sprites have no cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceError {
    /// Everything in the atlas is on the screen.
    Full,
    /// The asset files do not hold the sprite.
    Unreadable,
}

/// The cells of a session and what is known about each.
#[derive(Clone)]
pub struct CellStore {
    plain: AtlasImage,
    /// The colour and strength of the weather, and the same atlas under it.
    tinted: Option<([u8; 3], u8, AtlasImage)>,
    limit: usize,
    free: Vec<u16>,
    /// By cell: the pass that last used it. Its length is the number of cells ever handed out.
    used: Vec<u64>,
    /// By cell: the revision that last wrote it.
    changed: Vec<u64>,
    /// By cell: the sprite in it, unless its pixels were composed.
    keys: Vec<Option<SpriteKey>>,
    sprites: HashMap<SpriteKey, u16>,
    /// The cells of the map window.
    world: Vec<u16>,
    /// The cells of the window before it, for [`Self::undo_world`].
    last_world: Option<Vec<u16>>,
    evicted: Vec<u16>,
    pass: u64,
    /// The last revision that changed every cell.
    whole: u64,
    revision: u64,
    layouts: usize,
}

impl CellStore {
    /// Starts with the cells of `base`, which keep their numbers for good.
    #[must_use]
    pub fn new(base: &AtlasImage) -> Self {
        Self::with_limit(base, MAX_CELLS)
    }

    fn with_limit(base: &AtlasImage, limit: usize) -> Self {
        let cells = base.cell_count() as usize;
        let revision = next_revision();
        Self {
            plain: base.clone(),
            tinted: None,
            limit,
            free: Vec::new(),
            used: vec![KEPT; cells],
            changed: vec![revision; cells],
            keys: vec![None; cells],
            sprites: HashMap::new(),
            world: Vec::new(),
            last_world: None,
            evicted: Vec::new(),
            pass: 1,
            whole: revision,
            revision,
            layouts: 0,
        }
    }

    /// The atlas as it is drawn: under the weather, if there is any.
    #[must_use]
    pub fn atlas(&self) -> &AtlasImage {
        self.tinted
            .as_ref()
            .map_or(&self.plain, |(_, _, tinted)| tinted)
    }

    /// Changes with every pixel of [`Self::atlas`].
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// The cells written after the revision `seen`.
    pub fn changed_since(&self, seen: u64) -> impl Iterator<Item = u16> {
        let whole = self.whole > seen;
        (0_u16..)
            .zip(&self.changed)
            .filter(move |(_, changed)| whole || **changed > seen)
            .map(|(cell, _)| cell)
    }

    /// The newest revision that wrote one of `cells`.
    #[must_use]
    pub fn revision_of(&self, cells: impl IntoIterator<Item = u16>) -> u64 {
        cells
            .into_iter()
            .filter_map(|cell| self.changed.get(usize::from(cell)).copied())
            .fold(self.whole, u64::max)
    }

    /// How many cells are in use.
    #[must_use]
    pub fn cells(&self) -> usize {
        self.used.len() - self.free.len()
    }

    /// How often the texture changed its size.
    #[must_use]
    pub const fn layouts(&self) -> usize {
        self.layouts
    }

    /// The pixels of a cell without the weather, line by line.
    #[must_use]
    pub fn pixels(&self, cell: u16) -> Vec<u8> {
        read_cell(&self.plain, usize::from(cell))
    }

    /// Begins a new pass over everything on the screen.
    pub fn begin_pass(&mut self) {
        self.pass += 1;
    }

    /// The number of the current pass.
    #[must_use]
    pub const fn pass(&self) -> u64 {
        self.pass
    }

    /// Notes that the current pass shows a cell.
    pub fn touch(&mut self, cell: u16) {
        if let Some(used) = self.used.get_mut(usize::from(cell))
            && *used != KEPT
            && *used != FREE
        {
            *used = self.pass;
        }
    }

    /// Never gives up a cell that somebody knows by its number.
    pub fn keep(&mut self, cell: u16) {
        // A map window would release its cells again.
        self.world.retain(|held| *held != cell);
        if let Some(used) = self.used.get_mut(usize::from(cell)) {
            *used = KEPT;
        }
    }

    /// The cells that lost their pixels since the last call.
    pub fn take_evicted(&mut self) -> Vec<u16> {
        std::mem::take(&mut self.evicted)
    }

    /// Whether `wanted` more cells fit, after giving up what was not shown for the longest time.
    pub fn make_room(&mut self, wanted: usize) -> bool {
        let unused = self.limit.saturating_sub(self.used.len());
        let missing = wanted.saturating_sub(unused + self.free.len());
        if missing == 0 {
            return true;
        }
        let pass = self.pass;
        let mut old: Vec<_> = (0_u16..)
            .zip(&self.used)
            .filter(|(_, used)| **used != FREE && used.saturating_add(GRACE) < pass)
            .map(|(cell, used)| (*used, cell))
            .collect();
        old.sort_unstable();
        // Some more than wanted, so that the next new sprites do not search again.
        for (_, cell) in old.into_iter().take(missing + self.limit / 16) {
            let slot = usize::from(cell);
            if let Some(key) = self.keys[slot].take() {
                self.sprites.remove(&key);
            }
            self.used[slot] = FREE;
            self.free.push(cell);
            self.evicted.push(cell);
        }
        unused + self.free.len() >= wanted
    }

    /// Gives composed pixels a cell.
    pub fn append(&mut self, pixels: &[u8]) -> Option<u16> {
        self.insert(None, pixels)
    }

    /// The cells of some sprites; `read` decodes only those that have none yet.
    pub fn place(
        &mut self,
        cells: &[DrawCell],
        mut read: impl FnMut(SpriteKey) -> Option<Vec<u8>>,
    ) -> Result<Vec<u16>, PlaceError> {
        // First the ones that are there, so that making room does not give them up.
        let mut missing = BTreeSet::new();
        for key in cells.iter().map(key_of) {
            if let Some(slot) = self.sprites.get(&key).copied() {
                self.touch(slot);
            } else {
                missing.insert(key);
            }
        }
        if !self.make_room(missing.len()) {
            return Err(PlaceError::Full);
        }
        for key in missing {
            let pixels = read(key).ok_or(PlaceError::Unreadable)?;
            self.insert(Some(key), &pixels).ok_or(PlaceError::Full)?;
        }
        cells
            .iter()
            .map(|cell| {
                self.sprites
                    .get(&key_of(cell))
                    .copied()
                    .ok_or(PlaceError::Full)
            })
            .collect()
    }

    /// The cells of a new map window. They stay until the next window; the ones of the last
    /// window are free to go. A sprite that finds no room gets the black cell. `read` decodes
    /// only the sprites that have no cell yet.
    pub fn place_world<'a>(
        &mut self,
        cells: impl IntoIterator<Item = &'a DrawCell>,
        mut read: impl FnMut(u32, u32, u32) -> Result<Vec<u8>, String>,
    ) -> Result<BTreeMap<SpriteKey, u16>, String> {
        self.last_world = Some(self.leave_world());
        // In the order of the sprites, so that every sheet is decoded once.
        let mut slots: BTreeMap<_, _> = cells
            .into_iter()
            .map(|cell| (key_of(cell), BLACK_CELL))
            .collect();
        let mut missing = Vec::new();
        for (key, slot) in &mut slots {
            if let Some(cell) = self.sprites.get(key).copied() {
                *slot = cell;
                self.hold(cell);
            } else {
                missing.push(*key);
            }
        }
        self.make_room(missing.len());
        for key in missing {
            if self.free.is_empty() && self.used.len() >= self.limit {
                break;
            }
            let pixels =
                read(key.0, key.1, key.2).map_err(|error| format!("sprite {}: {error}", key.0))?;
            if let Some(cell) = self.insert(Some(key), &pixels) {
                slots.insert(key, cell);
                self.hold(cell);
            }
        }
        Ok(slots)
    }

    /// Goes back to the last map window, when the new one could not be shown.
    pub fn undo_world(&mut self) {
        let Some(cells) = self.last_world.take() else {
            return;
        };
        self.leave_world();
        for cell in cells {
            if self.used[usize::from(cell)] != FREE {
                self.hold(cell);
            }
        }
    }

    /// Forgets the window before this one.
    pub fn settle_world(&mut self) {
        self.last_world = None;
    }

    /// Lets go of the cells of the map window; they are the first to be given up.
    fn leave_world(&mut self) -> Vec<u16> {
        let left = self.pass.saturating_sub(GRACE + 1).max(FREE + 1);
        let cells = std::mem::take(&mut self.world);
        for cell in &cells {
            self.used[usize::from(*cell)] = left;
        }
        cells
    }

    /// Keeps a cell until the next map window.
    fn hold(&mut self, cell: u16) {
        let used = &mut self.used[usize::from(cell)];
        if *used != KEPT {
            *used = KEPT;
            self.world.push(cell);
        }
    }

    fn insert(&mut self, key: Option<SpriteKey>, pixels: &[u8]) -> Option<u16> {
        if !self.make_room(1) {
            return None;
        }
        let cell = if let Some(cell) = self.free.pop() {
            cell
        } else {
            let cell = u16::try_from(self.used.len()).ok()?;
            self.reach(self.used.len() + 1);
            self.used.push(FREE);
            self.changed.push(0);
            self.keys.push(None);
            cell
        };
        let slot = usize::from(cell);
        self.used[slot] = self.pass;
        self.keys[slot] = key;
        if let Some(key) = key {
            self.sprites.insert(key, cell);
        }
        self.revision = next_revision();
        self.changed[slot] = self.revision;
        write_cell(&mut self.plain, slot, pixels);
        if let Some((color, strength, tinted)) = &mut self.tinted {
            let mut pixels = pixels.to_vec();
            tint(&mut pixels, *color, *strength);
            write_cell(tinted, slot, &pixels);
        }
        Some(cell)
    }

    /// Makes the texture large enough for `cells`. The cells keep their pixels.
    fn reach(&mut self, cells: usize) {
        let columns = self.plain.columns as usize;
        if columns == ATLAS_COLUMNS && cells <= columns * self.plain.rows as usize {
            return;
        }
        let rows = cells
            .div_ceil(ATLAS_COLUMNS)
            .max(FIRST_ROWS)
            .next_power_of_two();
        let bytes = rows * ATLAS_COLUMNS * CELL_BYTES;
        if columns == ATLAS_COLUMNS {
            Arc::make_mut(&mut self.plain.rgba).resize(bytes, 0);
            self.plain.rows = rows as u32;
        } else {
            let mut wide = AtlasImage {
                cell_px: CELL_PX,
                columns: ATLAS_COLUMNS as u32,
                rows: rows as u32,
                rgba: Arc::new(vec![0; bytes]),
            };
            for slot in 0..self.used.len() {
                write_cell(&mut wide, slot, &read_cell(&self.plain, slot));
            }
            self.plain = wide;
        }
        if let Some((color, strength, tinted)) = &mut self.tinted {
            *tinted = weather_atlas(&self.plain, *color, *strength);
        }
        self.layouts += 1;
        self.change_all();
    }

    /// Puts the whole atlas under the weather, or takes it away. New cells follow by themselves.
    pub fn set_weather(&mut self, weather: Option<([u8; 3], u8)>) {
        let weather = weather.filter(|(_, strength)| *strength != 0);
        let now = self
            .tinted
            .as_ref()
            .map(|(color, strength, _)| (*color, *strength));
        if weather == now {
            return;
        }
        self.tinted = weather.map(|(color, strength)| {
            let tinted = weather_atlas(&self.plain, color, strength);
            (color, strength, tinted)
        });
        self.change_all();
    }

    fn change_all(&mut self) {
        self.revision = next_revision();
        self.whole = self.revision;
    }
}

const fn key_of(cell: &DrawCell) -> SpriteKey {
    (cell.sprite_id, cell.cell_x, cell.cell_y)
}

/// Where the lines of a cell start.
fn lines(columns: usize, slot: usize) -> impl Iterator<Item = usize> {
    let start = (slot / columns * CELL * columns + slot % columns) * LINE_BYTES;
    (0..CELL).map(move |line| start + line * columns * LINE_BYTES)
}

fn read_cell(atlas: &AtlasImage, slot: usize) -> Vec<u8> {
    lines(atlas.columns as usize, slot)
        .filter_map(|at| atlas.rgba.get(at..at + LINE_BYTES))
        .flatten()
        .copied()
        .collect()
}

fn write_cell(atlas: &mut AtlasImage, slot: usize, pixels: &[u8]) {
    let rgba = Arc::make_mut(&mut atlas.rgba);
    for (at, line) in lines(atlas.columns as usize, slot).zip(pixels.as_chunks::<LINE_BYTES>().0) {
        if let Some(target) = rgba.get_mut(at..at + LINE_BYTES) {
            target.copy_from_slice(line);
        }
    }
}

#[cfg(test)]
#[path = "cell_store/tests.rs"]
mod tests;
