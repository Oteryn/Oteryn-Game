//! What a Character wears while its last changes of gear are not saved.
//!
//! An equip that memory answered is an entry of the list of the Channel. Until its save the
//! worn rows show the gear before it. This ledger holds the difference, and it outlives a
//! dropped copy. While the store misses a change, the ledger is the truth: a read of the worn
//! rows of a live Character goes through [`OwnerCopies::wears`] or [`OwnerCopies::worn_read`].
//! Such a read needs no order with the save, because the revision of the equipment that it
//! carries says which changes it has.
//!
//! These read the rows without the ledger, and why they may:
//! - a transaction that writes them. [`ChannelSessionStates::server_item_write`] refuses it
//!   until the gear is saved, and a command of the player that uses the rows saves first;
//! - the first read of a session, the House and the Activity: nothing of theirs is unsaved;
//! - a write that compares the rows with the gear it was planned from, as the paid shot and the
//!   PvP hit do. It is refused until the save.
//!
//! [`ChannelSessionStates::server_item_write`]: crate::gameplay_transport::ChannelSessionStates::server_item_write
use super::*;
use crate::durability::character_equipment::{EquipmentSnapshot, WearFacts, WornMoves};
use crate::durability::owner_watch::stamped_equipment_revision;

#[derive(Default)]
pub(super) struct UnsavedWorn {
    /// The changes that no proof read has found in the store. They stay after that for the reads
    /// that began before the save, and go with the next change.
    moves: WornMoves,
    owed: bool,
}

/// An item and the time that it can still be worn.
type TimeLeft = ([u8; 16], u64);

impl UnsavedWorn {
    /// As [`OwnerCopies::owes_worn`].
    pub(super) const fn owed(&self) -> bool {
        self.owed
    }

    /// Whether a proof read found the worn rows without a change that memory made. Otherwise
    /// every change is saved.
    pub(super) fn await_save(&mut self, found: Option<&str>) -> bool {
        let Some(revision) = found.and_then(stamped_equipment_revision) else {
            return false;
        };
        self.owed &= self.moves.ahead_of(revision);
        self.owed
    }
}

impl OwnerCopies {
    /// What `session` wears, from a read of the stored rows.
    pub(in crate::gameplay_transport) fn wears(
        &self,
        session: GameSessionId,
        read: EquipmentSnapshot,
    ) -> EquipmentSnapshot {
        match self.lock() {
            Some(copies) => match copies.sessions.get(&session) {
                Some(entry) => entry.worn_moves.moves.settled(read),
                None => read,
            },
            None => read,
        }
    }

    /// As [`Self::wears`], for a read of the gear with its imbuements.
    pub(in crate::gameplay_transport) fn worn_read(
        &self,
        read: MovementEquipmentSnapshot,
    ) -> MovementEquipmentSnapshot {
        let session = read.fence().game_session_id;
        match self.lock() {
            Some(copies) => match copies.sessions.get(&session) {
                Some(entry) => read.settled(&entry.worn_moves.moves),
                None => read,
            },
            None => read,
        }
    }

    /// Whether the last proof read, or none since, found a change of gear missing in the store.
    /// The save itself may be up to one proof older.
    pub(in crate::gameplay_transport) fn owes_worn(&self, session: GameSessionId) -> bool {
        self.lock().is_some_and(|copies| {
            copies
                .sessions
                .get(&session)
                .is_some_and(|entry| entry.worn_moves.owed)
        })
    }

    /// What is known of an item that `session` took off in memory. Every command of the player that
    /// could change it drops this with the worn copy.
    pub(in crate::gameplay_transport) fn wear_facts(
        &self,
        session: GameSessionId,
        item: [u8; 16],
    ) -> Option<WearFacts> {
        self.lock()?
            .sessions
            .get(&session)?
            .taken_off
            .get(&item)
            .copied()
    }

    /// Wears `after` once `record` has put the change into the list. Both or neither. `None`: the
    /// gear is no longer `from`, and nothing has happened. `moved` are the items that the change
    /// put on or took off, all without an imbuement. `left` is the time that is left of what it
    /// took off, if that runs out while it is worn. `record` takes no lock but that of the list.
    pub(in crate::gameplay_transport) fn equip<E>(
        &self,
        from: &Arc<MovementEquipmentSnapshot>,
        after: &EquipmentSnapshot,
        (moved, left): (&[[u8; 16]], Option<TimeLeft>),
        record: impl FnOnce() -> Result<(), E>,
    ) -> Option<Result<(), E>> {
        let mut copies = self.proven()?;
        let drops = copies.next_drop();
        let entry = copies.sessions.get_mut(&from.fence().game_session_id)?;
        entry
            .worn
            .as_ref()
            .filter(|held| Arc::ptr_eq(&held.read, from))?;
        if let Err(refused) = record() {
            return Some(Err(refused));
        }
        for item in &from.equipment().items {
            if moved.contains(&item.item_instance_id) {
                let time = left.filter(|(timed, _)| *timed == item.item_instance_id);
                let facts = WearFacts {
                    tier: item.tier,
                    state_revision: item.state_revision.saturating_add(1),
                    bare: time.is_none(),
                    time: time.map(|(_, left)| left),
                };
                entry.taken_off.insert(item.item_instance_id, facts);
            }
        }
        let read = Arc::new(from.wearing(after.clone()));
        let stamp = read.watch_stamp();
        if !std::mem::replace(&mut entry.worn_moves.owed, true) {
            entry.worn_moves.moves = WornMoves::default();
        }
        entry.worn_moves.moves.record(after, moved);
        entry.drops = drops;
        // The next swing takes its weapon anew, and the next proof knows the gear it takes.
        entry.gear_moves = drops;
        if let Some(gear) = entry.gear.as_mut() {
            gear.worn.clone_from(&stamp);
            gear.since = Instant::now();
        }
        entry.worn = Some(Worn { read, stamp });
        // The last stored cast read the gear before this change.
        entry.cast = None;
        Some(Ok(()))
    }
}
