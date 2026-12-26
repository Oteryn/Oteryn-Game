//! Which slot an actor's placement identity names.
//!
//! An identity is a digest of the exact actor reference, so looking for one by asking every actor
//! costs a digest for each creature of the World. It depends on nothing but the scope, the slot
//! and the slot's generation: once read it stays true, also in a copy of the carrier, so all the
//! copies share this memory and no writer keeps it.

use std::collections::BTreeMap;

pub(in crate::carrier) type Identity = [u8; 16];

#[derive(Debug, Default)]
pub(in crate::carrier) struct IdentityIndex {
    /// The ownership generation the identities were read under.
    scope_generation: u64,
    /// The generation and identity last read for each slot.
    read: Vec<Option<(u64, Identity)>>,
    slots: BTreeMap<Identity, usize>,
    /// Where the next bounded reading goes on.
    cursor: usize,
}

impl IdentityIndex {
    /// Forgets everything when the slots now belong to another scope generation.
    pub(in crate::carrier) fn follow(&mut self, scope_generation: u64, slots: usize) {
        if self.scope_generation != scope_generation || self.read.len() != slots {
            *self = Self {
                scope_generation,
                read: vec![None; slots],
                ..Self::default()
            };
        }
    }

    /// Keeps the identity of the actor of `generation` in `slot`, digested only the first time.
    pub(in crate::carrier) fn learn(
        &mut self,
        slot: usize,
        generation: u64,
        identity: impl FnOnce() -> Identity,
    ) {
        let Some(read) = self.read.get_mut(slot) else {
            return;
        };
        if read.is_some_and(|(held, _)| held == generation) {
            return;
        }
        let identity = identity();
        if let Some((_, old)) = read.replace((generation, identity)) {
            self.slots.remove(&old);
        }
        self.slots.insert(identity, slot);
    }

    /// The slot and generation `identity` names, if it was read.
    pub(in crate::carrier) fn named(&self, identity: &Identity) -> Option<(usize, u64)> {
        let slot = *self.slots.get(identity)?;
        let (generation, _) = (*self.read.get(slot)?)?;
        Some((slot, generation))
    }

    /// The next `count` slots to read, going round.
    pub(in crate::carrier) fn next_slots(&mut self, count: usize) -> std::ops::Range<usize> {
        let first = if self.cursor < self.read.len() {
            self.cursor
        } else {
            0
        };
        let last = self.read.len().min(first.saturating_add(count));
        self.cursor = last;
        first..last
    }
}
