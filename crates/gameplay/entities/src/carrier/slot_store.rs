//! The fixed actor slots of one carrier, held in small shared chunks.
//!
//! A staged operation (a spell batch, a creature step, a summon, a spawn realization) works on
//! a copy of the carrier or keeps one for its rollback. One plain slot array made each such copy
//! duplicate every creature of the World, which held the Channel owner for hundreds of
//! milliseconds. Here a copy shares the chunks and duplicates only the chunks written while
//! both copies live.
//!
//! Each chunk also remembers which of its slots hold a player and which hold a creature with a
//! native health event. Every mutable access forgets that answer and the next question reads
//! the chunk again, so no writer keeps an index and a question about the few players does not
//! visit the World's creatures.

use super::Slot;
use std::{
    ops::{Deref, DerefMut, Index, IndexMut},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

const CHUNK_SLOTS: usize = 16;
/// Set once a chunk's answer was read from its slots; no answer has it clear.
const KNOWN: u64 = 1 << (u64::BITS - 1);
/// The answer holds one bit per slot for players, then one per slot for health events.
const HEALTH_EVENT_SHIFT: usize = CHUNK_SLOTS;

pub type SlotIter<'a> = std::iter::FlatMap<
    std::slice::Iter<'a, Arc<[Slot]>>,
    std::slice::Iter<'a, Slot>,
    fn(&'a Arc<[Slot]>) -> std::slice::Iter<'a, Slot>,
>;

#[derive(Debug)]
pub struct SlotStore {
    chunks: Vec<Arc<[Slot]>>,
    roles: Vec<AtomicU64>,
    len: usize,
}

impl SlotStore {
    pub(super) fn new(slots: Vec<Slot>) -> Self {
        let len = slots.len();
        let mut chunks = Vec::with_capacity(len.div_ceil(CHUNK_SLOTS));
        let mut slots = slots.into_iter();
        while slots.len() > 0 {
            chunks.push(slots.by_ref().take(CHUNK_SLOTS).collect());
        }
        let roles = chunks.iter().map(|_| AtomicU64::new(0)).collect();
        Self { chunks, roles, len }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, index: usize) -> Option<&Slot> {
        self.chunks
            .get(index / CHUNK_SLOTS)?
            .get(index % CHUNK_SLOTS)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut Slot> {
        (index < self.len).then(|| &mut self[index])
    }

    pub fn iter(&self) -> SlotIter<'_> {
        self.chunks.iter().flat_map(|chunk| chunk.iter())
    }

    /// The slots holding a player actor, in slot order.
    pub(super) fn player_indexes(&self) -> impl Iterator<Item = usize> + '_ {
        self.indexes_with(0)
    }

    /// The slots holding a creature whose kind has a native health event, in slot order.
    pub(super) fn health_event_indexes(&self) -> impl Iterator<Item = usize> + '_ {
        self.indexes_with(HEALTH_EVENT_SHIFT)
    }

    fn indexes_with(&self, shift: usize) -> impl Iterator<Item = usize> + '_ {
        self.chunks.iter().zip(&self.roles).enumerate().flat_map(
            move |(chunk_index, (chunk, known))| {
                let roles = chunk_roles(chunk, known) >> shift;
                (0..CHUNK_SLOTS)
                    .take_while(move |_| roles & ((1 << CHUNK_SLOTS) - 1) != 0)
                    .filter(move |offset| roles & (1 << offset) != 0)
                    .map(move |offset| chunk_index * CHUNK_SLOTS + offset)
            },
        )
    }
}

/// The chunk's answer, read from its slots when a write forgot it. Concurrent readers store the
/// same value, because a write needs the exclusive borrow.
fn chunk_roles(chunk: &[Slot], known: &AtomicU64) -> u64 {
    let roles = known.load(Ordering::Relaxed);
    if roles & KNOWN != 0 {
        return roles;
    }
    let roles = chunk
        .iter()
        .enumerate()
        .fold(KNOWN, |roles, (offset, slot)| match slot {
            Slot::Occupied { .. } => roles | 1 << offset,
            Slot::CreatureOccupied {
                target_identity, ..
            } if std::str::from_utf8(target_identity).is_ok_and(
                oteryn_gameplay_content::content::native_monster_callbacks::requires_native_health_event,
            ) =>
            {
                roles | 1 << (HEALTH_EVENT_SHIFT + offset)
            }
            _ => roles,
        });
    known.store(roles, Ordering::Relaxed);
    roles
}

impl Index<usize> for SlotStore {
    type Output = Slot;

    fn index(&self, index: usize) -> &Slot {
        &self.chunks[index / CHUNK_SLOTS][index % CHUNK_SLOTS]
    }
}

impl IndexMut<usize> for SlotStore {
    fn index_mut(&mut self, index: usize) -> &mut Slot {
        let chunk = index / CHUNK_SLOTS;
        *self.roles[chunk].get_mut() = 0;
        &mut Arc::make_mut(&mut self.chunks[chunk])[index % CHUNK_SLOTS]
    }
}

impl Clone for SlotStore {
    fn clone(&self) -> Self {
        Self {
            chunks: self.chunks.clone(),
            roles: self
                .roles
                .iter()
                .map(|roles| AtomicU64::new(roles.load(Ordering::Relaxed)))
                .collect(),
            len: self.len,
        }
    }
}

impl PartialEq for SlotStore {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len
            && self
                .chunks
                .iter()
                .zip(&other.chunks)
                .all(|(left, right)| Arc::ptr_eq(left, right) || left == right)
    }
}

impl Eq for SlotStore {}

impl<'a> IntoIterator for &'a SlotStore {
    type Item = &'a Slot;
    type IntoIter = SlotIter<'a>;

    fn into_iter(self) -> SlotIter<'a> {
        self.iter()
    }
}

/// A list that a copy of the carrier shares until one of the two writes to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SharedList<T>(Arc<Vec<T>>);

impl<T> From<Vec<T>> for SharedList<T> {
    fn from(entries: Vec<T>) -> Self {
        Self(Arc::new(entries))
    }
}

impl<T> Deref for SharedList<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

impl<T: Clone> DerefMut for SharedList<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        Arc::make_mut(&mut self.0)
    }
}

impl<'a, T> IntoIterator for &'a SharedList<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
