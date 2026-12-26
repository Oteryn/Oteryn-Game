//! The fixed actor slots of one carrier, held in small shared chunks.
//!
//! A staged operation (a spell batch, a creature step, a summon, a spawn realization) works on
//! a copy of the carrier or keeps one for its rollback. One plain slot array made each such copy
//! duplicate every creature of the World, which held the Channel owner for hundreds of
//! milliseconds. Here a copy shares the chunks and duplicates only the chunks written while
//! both copies live.
//!
//! Each chunk also remembers which of its slots answer the questions a turn asks again and again:
//! which hold a player, an NPC, a mastered creature, a creature of a linked encounter or with a
//! native health event or a pending spell reservation, and which may stand on or near a given cell. Every mutable access forgets the
//! chunk's answer and the next question reads the chunk again, so no writer keeps an index and a
//! question about a few actors does not visit the World's creatures. The slots also lie in
//! buckets by map area ([`cell_index`]) for the questions about a place. An answer only names
//! candidates: the caller checks each named slot as it checked every slot before.

mod cell_index;
mod identity_index;

pub(super) use identity_index::IdentityIndex;

use super::{LocalPosition, PreProductionPositionContext, Slot, VersionedPosition};
use oteryn_gameplay_content::content::native_monster_callbacks::requires_native_health_event;
use std::{
    ops::{Deref, DerefMut, Index, IndexMut},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

const CHUNK_SLOTS: usize = 16;
const ROLES_PER_WORD: usize = u64::BITS as usize / CHUNK_SLOTS;
const ROLE_WORDS: usize = 2;
/// Set in [`ChunkAnswer::context`] once the chunk's answer was read from its slots.
const KNOWN: u64 = 1 << (u64::BITS - 1);
/// The positions of one chunk have more than one context, so any question names all its slots.
const MIXED_CONTEXTS: u64 = 1;
/// The cell key of a slot every question about a cell must look at: an actor without a position
/// or one whose pending reservation may relocate somebody.
const ANY_CELL: u64 = u64::MAX;
const NO_CELL: u64 = u64::MAX - 1;

/// What a slot holds, one bit per slot of its chunk for each role.
#[derive(Clone, Copy)]
enum Role {
    Player = 0,
    HealthEvent = 1,
    Mastered = 2,
    Reservation = 3,
    Npc = 4,
    LinkedWave = 5,
}

#[derive(Debug, Default)]
struct ChunkAnswer {
    roles: [AtomicU64; ROLE_WORDS],
    /// [`KNOWN`] and the key of the one context of the chunk's positions, zero without any.
    context: AtomicU64,
}

pub type SlotIter<'a> = std::iter::FlatMap<
    std::slice::Iter<'a, Arc<[Slot]>>,
    std::slice::Iter<'a, Slot>,
    fn(&'a Arc<[Slot]>) -> std::slice::Iter<'a, Slot>,
>;

#[derive(Debug)]
pub struct SlotStore {
    chunks: Vec<Arc<[Slot]>>,
    answers: Vec<ChunkAnswer>,
    /// The cell key of each slot, valid while its chunk's answer is known.
    cells: Vec<AtomicU64>,
    /// Asked under the owner's lock, so nobody waits for it.
    index: Mutex<cell_index::CellIndex>,
    /// Shared by every copy: an identity never changes its meaning.
    identities: Arc<Mutex<identity_index::IdentityIndex>>,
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
        Self {
            answers: chunks.iter().map(|_| ChunkAnswer::default()).collect(),
            cells: (0..len).map(|_| AtomicU64::new(NO_CELL)).collect(),
            index: Mutex::new(cell_index::CellIndex::new(len, chunks.len())),
            identities: Arc::default(),
            chunks,
            len,
        }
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

    /// The slots holding a player actor, in slot order like every answer below.
    pub(super) fn player_indexes(&self) -> impl Iterator<Item = usize> + '_ {
        self.indexes_with(Role::Player)
    }

    /// The slots holding a creature whose kind has a native health event.
    pub(super) fn health_event_indexes(&self) -> impl Iterator<Item = usize> + '_ {
        self.indexes_with(Role::HealthEvent)
    }

    /// The slots holding a placed NPC.
    pub(super) fn npc_indexes(&self) -> impl Iterator<Item = usize> + '_ {
        self.indexes_with(Role::Npc)
    }

    /// The slots holding a creature that owns or belongs to linked encounter waves.
    pub(super) fn linked_wave_indexes(&self) -> impl Iterator<Item = usize> + '_ {
        self.indexes_with(Role::LinkedWave)
    }

    fn indexes_with(&self, role: Role) -> impl Iterator<Item = usize> + '_ {
        let (word, shift) = role_bit(role);
        (0..self.chunks.len()).flat_map(move |chunk| {
            self.know(chunk);
            let roles = self.answers[chunk].roles[word].load(Ordering::Relaxed);
            let mut left = (roles >> shift) & ((1 << CHUNK_SLOTS) - 1);
            std::iter::from_fn(move || {
                let offset = (left != 0).then(|| left.trailing_zeros() as usize)?;
                left &= left - 1;
                Some(chunk * CHUNK_SLOTS + offset)
            })
        })
    }

    /// The slots a question about `cell` under `context` must look at: every actor standing
    /// there, every actor whose place is not known and every one placed under another context.
    pub(super) fn indexes_at(
        &self,
        context: PreProductionPositionContext,
        cell: LocalPosition,
    ) -> impl Iterator<Item = usize> + '_ {
        let key = cell_key(&cell);
        self.indexes_where(context, cell, 0, move |held| held == key)
    }

    /// The slots a question about the cells at most `reach` columns and rows from `centre`, on
    /// any floor, must look at. The same uncertain slots as in [`Self::indexes_at`] are named.
    pub(super) fn indexes_near(
        &self,
        context: PreProductionPositionContext,
        centre: LocalPosition,
        reach: u16,
    ) -> impl Iterator<Item = usize> + '_ {
        let reach = u32::from(reach);
        self.indexes_where(context, centre, reach, move |key| {
            cell_column_row(key).is_some_and(|(x, y)| {
                x.abs_diff(centre.x) <= reach && y.abs_diff(centre.y) <= reach
            })
        })
    }

    /// The memory of which slot each placement identity names.
    pub(super) fn identities(&self) -> MutexGuard<'_, identity_index::IdentityIndex> {
        self.identities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn cell_index(&self) -> MutexGuard<'_, cell_index::CellIndex> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The slots that `wanted` accepts and the uncertain ones, read from the areas within `reach`
    /// of `centre`, or from every slot when the areas cannot answer.
    fn indexes_where(
        &self,
        context: PreProductionPositionContext,
        centre: LocalPosition,
        reach: u32,
        wanted: impl Fn(u64) -> bool + Copy,
    ) -> std::vec::IntoIter<usize> {
        let context = context_key(&context);
        let named = self
            .cell_index()
            .candidates(self, context, (centre.x, centre.y), reach);
        if let Some(mut slots) = named {
            slots.retain(|slot| {
                let key = self.cells[*slot].load(Ordering::Relaxed);
                key == ANY_CELL || wanted(key)
            });
            return slots.into_iter();
        }
        let every: Vec<usize> = self.every_index_where(context, wanted).collect();
        every.into_iter()
    }

    fn every_index_where(
        &self,
        context: u64,
        wanted: impl Fn(u64) -> bool + Copy,
    ) -> impl Iterator<Item = usize> {
        (0..self.chunks.len()).flat_map(move |chunk| {
            let held = self.know(chunk);
            let first = chunk * CHUNK_SLOTS;
            let every = held != 0 && held != context;
            self.cells[first..self.len.min(first + CHUNK_SLOTS)]
                .iter()
                .enumerate()
                .filter(move |(_, key)| {
                    let key = key.load(Ordering::Relaxed);
                    every || key == ANY_CELL || wanted(key)
                })
                .map(move |(offset, _)| first + offset)
        })
    }

    /// The slots holding a player actor, each with its index.
    pub(super) fn player_slots(&self) -> impl Iterator<Item = (usize, &Slot)> + '_ {
        self.player_indexes().map(|index| (index, &self[index]))
    }

    /// The slots holding a creature that has a master, each with its index.
    pub(super) fn mastered_slots(&self) -> impl Iterator<Item = (usize, &Slot)> + '_ {
        self.indexes_with(Role::Mastered)
            .map(|index| (index, &self[index]))
    }

    /// The slots whose actor has a pending spell reservation.
    pub(super) fn reservation_slots(&self) -> impl Iterator<Item = &Slot> + '_ {
        self.indexes_with(Role::Reservation)
            .map(|index| &self[index])
    }

    /// The slots [`Self::indexes_at`] names, each with its index.
    pub(super) fn slots_at(
        &self,
        context: PreProductionPositionContext,
        cell: LocalPosition,
    ) -> impl Iterator<Item = (usize, &Slot)> + '_ {
        self.indexes_at(context, cell)
            .map(|index| (index, &self[index]))
    }

    /// Reads the chunk's answer from its slots when a write forgot it, and returns the key of its
    /// positions' context. Concurrent readers store the same values, because a write needs the
    /// exclusive borrow, and publish them before [`KNOWN`].
    fn know(&self, chunk: usize) -> u64 {
        let answer = &self.answers[chunk];
        let known = answer.context.load(Ordering::Acquire);
        if known & KNOWN != 0 {
            return known & !KNOWN;
        }
        let mut roles = [0; ROLE_WORDS];
        let mut context = 0;
        for (offset, slot) in self.chunks[chunk].iter().enumerate() {
            let mut hold = |role: Role| {
                let (word, shift) = role_bit(role);
                roles[word] |= 1_u64 << (shift + offset);
            };
            let mut placed = |version: &VersionedPosition| {
                let key = context_key(&version.context);
                context = if context == 0 || context == key {
                    key
                } else {
                    MIXED_CONTEXTS
                };
                cell_key(&version.position)
            };
            let (combat, mut cell) = match slot {
                Slot::Occupied {
                    position,
                    spell_combat,
                    ..
                } => {
                    hold(Role::Player);
                    (
                        Some(spell_combat),
                        position.as_ref().map_or(ANY_CELL, &mut placed),
                    )
                }
                Slot::CreatureOccupied {
                    target_identity,
                    companion,
                    position,
                    spell_combat,
                    ..
                } => {
                    if std::str::from_utf8(target_identity).is_ok_and(requires_native_health_event)
                    {
                        hold(Role::HealthEvent);
                    }
                    if companion
                        .as_ref()
                        .is_some_and(|companion| companion.master.is_some())
                    {
                        hold(Role::Mastered);
                    }
                    if spell_combat.linked_waves.is_some()
                        || spell_combat.linked_wave_parent.is_some()
                    {
                        hold(Role::LinkedWave);
                    }
                    (
                        Some(spell_combat),
                        position.as_ref().map_or(ANY_CELL, &mut placed),
                    )
                }
                Slot::NpcOccupied { position, .. } => {
                    hold(Role::Npc);
                    (None, placed(position))
                }
                Slot::CreatureReserved { .. } => (None, ANY_CELL),
                Slot::VacantReusable { .. } | Slot::Exhausted { .. } => (None, NO_CELL),
            };
            if combat.is_some_and(|combat| combat.pending_owner.is_some()) {
                hold(Role::Reservation);
                cell = ANY_CELL;
            }
            self.cells[chunk * CHUNK_SLOTS + offset].store(cell, Ordering::Relaxed);
        }
        for (word, held) in answer.roles.iter().zip(roles) {
            word.store(held, Ordering::Relaxed);
        }
        answer.context.store(context | KNOWN, Ordering::Release);
        context
    }
}

/// Mixes the parts of a key; a clash only names one more candidate.
fn mix(parts: [u64; 4]) -> u64 {
    parts.into_iter().fold(0, |key: u64, part| {
        (key ^ part)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(29)
    })
}

/// The carrier refuses positions of another scope, so the scope itself is not part of the key.
fn context_key(context: &PreProductionPositionContext) -> u64 {
    let key = mix([
        context.scope_generation.get(),
        context.coordinate_frame_marker,
        context.map_revision_marker,
        context.content_generation_marker,
    ]);
    // Neither zero nor MIXED_CONTEXTS, and without the KNOWN bit.
    (key & !KNOWN) | 2
}

/// The word of [`ChunkAnswer::roles`] that holds `role` and the shift of its first slot.
fn role_bit(role: Role) -> (usize, usize) {
    let role = role as usize;
    (role / ROLES_PER_WORD, role % ROLES_PER_WORD * CHUNK_SLOTS)
}

/// A column or row is kept in 23 bits, far beyond any map; a place outside is [`ANY_CELL`].
const AXIS_BITS: u32 = 23;
const AXIS_HALF: i32 = 1 << (AXIS_BITS - 1);

/// Column, row and floor of one cell, below [`NO_CELL`].
fn cell_key(cell: &LocalPosition) -> u64 {
    let axis = |value: i32| {
        u64::try_from(value.checked_add(AXIS_HALF)?)
            .ok()
            .filter(|value| *value < 1 << AXIS_BITS)
    };
    match (axis(cell.x), axis(cell.y)) {
        (Some(x), Some(y)) => {
            (x << (AXIS_BITS + 16)) | (y << 16) | u64::from(cell.floor.cast_unsigned())
        }
        _ => ANY_CELL,
    }
}

/// The column and row of a [`cell_key`]; `None` for a slot without a known cell.
fn cell_column_row(key: u64) -> Option<(i32, i32)> {
    if key >= NO_CELL {
        return None;
    }
    let axis = |value: u64| {
        i32::try_from(value & ((1 << AXIS_BITS) - 1))
            .ok()
            .map(|value| value - AXIS_HALF)
    };
    Some((axis(key >> (AXIS_BITS + 16))?, axis(key >> 16)?))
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
        *self.answers[chunk].context.get_mut() = 0;
        self.index
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .forget(chunk);
        &mut Arc::make_mut(&mut self.chunks[chunk])[index % CHUNK_SLOTS]
    }
}

impl Clone for SlotStore {
    fn clone(&self) -> Self {
        Self {
            chunks: self.chunks.clone(),
            answers: self
                .answers
                .iter()
                .map(|answer| {
                    // First, so a copied answer is never known without its roles and cells.
                    let context = answer.context.load(Ordering::Acquire);
                    ChunkAnswer {
                        roles: std::array::from_fn(|word| {
                            AtomicU64::new(answer.roles[word].load(Ordering::Relaxed))
                        }),
                        context: AtomicU64::new(context),
                    }
                })
                .collect(),
            cells: self
                .cells
                .iter()
                .map(|cell| AtomicU64::new(cell.load(Ordering::Relaxed)))
                .collect(),
            index: Mutex::new(self.cell_index().clone()),
            identities: Arc::clone(&self.identities),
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

impl<T> FromIterator<T> for SharedList<T> {
    fn from_iter<I: IntoIterator<Item = T>>(entries: I) -> Self {
        Vec::from_iter(entries).into()
    }
}

impl<T> Default for SharedList<T> {
    fn default() -> Self {
        Vec::new().into()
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
