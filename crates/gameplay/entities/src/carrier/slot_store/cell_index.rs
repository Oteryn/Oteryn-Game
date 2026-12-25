//! Which slots stand in which part of the map.
//!
//! "Who stands on this tile" is asked for every tile of every path, step and view. Reading the
//! cell key of each slot for it cost the whole World each time. Here the slots lie in buckets by
//! map area, so a question reads the actors of a few areas. A write names its chunk as stale and
//! the next question puts the slots of the stale chunks into their buckets again, so the index
//! has no writer of its own and an answer still only names candidates.

use super::{ANY_CELL, CHUNK_SLOTS, NO_CELL, SlotStore, cell_column_row};
use std::collections::BTreeMap;
use std::sync::{Arc, atomic::Ordering};

/// A power of two. A copy of the carrier shares each bucket until one of the two writes to it.
const BUCKETS: usize = 1_024;
/// The side of one area is 16 tiles: a screen is a few areas, one area a few actors.
const AREA_SHIFT: u32 = 4;
const NOWHERE: u16 = u16::MAX;
const LOOSE: u16 = u16::MAX - 1;

#[derive(Debug, Clone)]
pub(super) struct CellIndex {
    buckets: Vec<Arc<Vec<u32>>>,
    /// The slots that every question must look at.
    loose: Arc<Vec<u32>>,
    /// The bucket each slot lies in, [`LOOSE`] or [`NOWHERE`].
    placed: Arc<Vec<u16>>,
    /// The position context of each chunk and how many chunks hold each context.
    held: Arc<Vec<u64>>,
    contexts: BTreeMap<u64, usize>,
    stale: Vec<u32>,
    is_stale: Vec<bool>,
}

fn bucket_of(column: i64, row: i64) -> u16 {
    let mixed = column
        .wrapping_mul(73_856_093)
        .wrapping_add(row.wrapping_mul(19_349_663));
    u16::try_from(mixed.rem_euclid(BUCKETS as i64)).unwrap_or(LOOSE)
}

fn place_of(key: u64) -> u16 {
    match key {
        NO_CELL => NOWHERE,
        ANY_CELL => LOOSE,
        key => cell_column_row(key).map_or(LOOSE, |(x, y)| {
            bucket_of(i64::from(x >> AREA_SHIFT), i64::from(y >> AREA_SHIFT))
        }),
    }
}

impl CellIndex {
    pub(super) fn new(slots: usize, chunks: usize) -> Self {
        Self {
            buckets: vec![Arc::default(); BUCKETS],
            loose: Arc::default(),
            placed: Arc::new(vec![NOWHERE; slots]),
            held: Arc::new(vec![0; chunks]),
            contexts: BTreeMap::new(),
            stale: (0..chunks)
                .filter_map(|chunk| chunk.try_into().ok())
                .collect(),
            is_stale: vec![true; chunks],
        }
    }

    pub(super) fn forget(&mut self, chunk: usize) {
        if !std::mem::replace(&mut self.is_stale[chunk], true)
            && let Ok(chunk) = chunk.try_into()
        {
            self.stale.push(chunk);
        }
    }

    fn list(&mut self, place: u16) -> Option<&mut Vec<u32>> {
        match place {
            NOWHERE => None,
            LOOSE => Some(Arc::make_mut(&mut self.loose)),
            bucket => self.buckets.get_mut(usize::from(bucket)).map(Arc::make_mut),
        }
    }

    fn settle(&mut self, store: &SlotStore) {
        for chunk in std::mem::take(&mut self.stale) {
            let at = chunk as usize;
            self.is_stale[at] = false;
            let context = store.know(at);
            if self.held[at] != context {
                let before = std::mem::replace(&mut Arc::make_mut(&mut self.held)[at], context);
                if let Some(count) = self.contexts.get_mut(&before) {
                    *count -= 1;
                    if *count == 0 {
                        self.contexts.remove(&before);
                    }
                }
                if context != 0 {
                    *self.contexts.entry(context).or_default() += 1;
                }
            }
            let first = at * CHUNK_SLOTS;
            for index in first..store.len.min(first + CHUNK_SLOTS) {
                let place = place_of(store.cells[index].load(Ordering::Relaxed));
                let before = self.placed[index];
                if place == before {
                    continue;
                }
                Arc::make_mut(&mut self.placed)[index] = place;
                let Ok(slot) = u32::try_from(index) else {
                    continue;
                };
                if let Some(list) = self.list(before)
                    && let Some(at) = list.iter().position(|held| *held == slot)
                {
                    list.swap_remove(at);
                }
                if let Some(list) = self.list(place) {
                    list.push(slot);
                }
            }
        }
    }

    /// The slots that may stand at most `reach` columns and rows from the centre, in slot order.
    /// `None` when the areas do not narrow the question: another position context lives in the
    /// store, or the question is about most of the map.
    pub(super) fn candidates(
        &mut self,
        store: &SlotStore,
        context: u64,
        (x, y): (i32, i32),
        reach: u32,
    ) -> Option<Vec<usize>> {
        self.settle(store);
        if self.contexts.keys().any(|held| *held != context) {
            return None;
        }
        let areas = |at: i32| {
            let (at, reach) = (i64::from(at), i64::from(reach));
            ((at - reach) >> AREA_SHIFT, (at + reach) >> AREA_SHIFT)
        };
        let ((left, right), (top, bottom)) = (areas(x), areas(y));
        if (right - left + 1).saturating_mul(bottom - top + 1) > BUCKETS as i64 / 4 {
            return None;
        }
        let mut buckets: Vec<u16> = (left..=right)
            .flat_map(|column| (top..=bottom).map(move |row| bucket_of(column, row)))
            .collect();
        buckets.sort_unstable();
        buckets.dedup();
        let mut slots: Vec<usize> = buckets
            .into_iter()
            .filter_map(|bucket| self.buckets.get(usize::from(bucket)))
            .chain(std::iter::once(&self.loose))
            .flat_map(|slots| slots.iter().map(|slot| *slot as usize))
            .collect();
        slots.sort_unstable();
        Some(slots)
    }
}
