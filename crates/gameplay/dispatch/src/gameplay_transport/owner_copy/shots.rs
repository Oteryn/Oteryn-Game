//! The ammunition of shots that hit already and whose use is not saved yet.
//!
//! A shot out of a quiver is an entry of the list of the Channel
//! ([`super::super::channel_journal::ChannelJournal::record_beside`]). Until its save the stored
//! stack still has the unit. This ledger holds what each such stack really has, and every read
//! of a worn quiver goes through it. It outlives a dropped copy. A row goes once a proof read
//! shows the stored stack at its revision or later.
use super::*;
use crate::durability::item_loop_move::LoopContainer;
use crate::durability::item_transfer::{BackpackEntry, InventoryItem};
use crate::durability::owner_watch::stamped_quiver_entry;

/// One stack after its unsaved shots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Left {
    /// Nothing: the last unit is shot, and the stack is no longer in the quiver.
    quantity: u32,
    state_revision: u64,
    since: Instant,
}

#[derive(Debug, Default)]
pub(super) struct UnsavedShots(std::collections::BTreeMap<[u8; 16], Left>);

impl UnsavedShots {
    fn left(&self, item: [u8; 16], state_revision: u64) -> Option<Left> {
        self.0
            .get(&item)
            .copied()
            .filter(|left| left.state_revision > state_revision)
    }

    fn settle(&self, entries: &mut Vec<EquippedItem>) {
        entries.retain_mut(
            |entry| match self.left(entry.item_instance_id, entry.state_revision) {
                Some(left) => {
                    entry.quantity = left.quantity;
                    entry.state_revision = left.state_revision;
                    left.quantity > 0
                }
                None => true,
            },
        );
    }

    /// The stored stamps of a proof read as they will be once the shots are saved. A stamp that
    /// cannot be read stays and is compared as it is.
    pub(super) fn settled_stamps(&self, found: &[String]) -> Vec<String> {
        found
            .iter()
            .filter_map(|stamp| {
                let left = stamped_quiver_entry(stamp)
                    .and_then(|(item, revision)| self.left(item, revision));
                match left {
                    None => Some(stamp.clone()),
                    Some(left) if left.quantity == 0 => None,
                    Some(left) => {
                        let mut parts = stamp.splitn(4, ':');
                        let mut part = || parts.next().unwrap_or_default();
                        let (slot, tier, item) = (part(), part(), part());
                        Some(format!(
                            "{slot}:{tier}:{item}:{}:{}",
                            left.state_revision, left.quantity
                        ))
                    }
                }
            })
            .collect()
    }

    /// Forget the rows that a proof read, which began at `started`, found in the store.
    pub(super) fn forget_saved(&mut self, found: &[String], started: Instant) {
        self.0.retain(|item, left| {
            left.since >= started
                || found
                    .iter()
                    .filter_map(|stamp| stamped_quiver_entry(stamp))
                    .any(|(id, revision)| id == *item && revision < left.state_revision)
        });
    }
}

fn carried(item: &EquippedItem) -> InventoryItem {
    InventoryItem {
        item_instance_id: item.item_instance_id,
        definition: item.definition.clone(),
        quantity: item.quantity,
    }
}

impl QuiverCopy {
    /// As [`Self::after`], and without the stack when its last unit went.
    fn after_shot(&self, spent: &DurableInventoryConsumption) -> Option<Self> {
        if let Some(next) = self.after(spent) {
            return Some(next);
        }
        let last = spent.quantity_before == 1
            && spent.quantity_after == 0
            && matches!(spent.custody, InventoryCustody::Container { .. });
        let at = self.entries.iter().position(|entry| {
            entry.item_instance_id == spent.item_instance_id
                && entry.quantity == 1
                && entry.state_revision == spent.state_revision
        });
        let mut entries = self.entries.as_ref().clone();
        entries.remove(at.filter(|_| last)?);
        Some(Self {
            entries: Arc::new(entries),
            slots: self.slots.clone(),
            places: Arc::clone(&self.places),
        })
    }
}

impl OwnerCopies {
    /// The worn quiver of `stack` and its place there, when the copy holds exactly this stack.
    pub(in crate::gameplay_transport) fn quiver_place(
        &self,
        session: GameSessionId,
        stack: &EquippedItem,
    ) -> Option<([u8; 16], u64)> {
        let copies = self.proven()?;
        let quiver = copies.sessions.get(&session)?.quiver.as_ref()?;
        quiver.entries.contains(stack).then_some(())?;
        quiver.places.get(&stack.item_instance_id).copied()
    }

    /// Takes one unit out of the quiver copy once `record` has put the shot into the list. Both
    /// or neither: `false` changes nothing. `record` takes no lock but that of the list.
    pub(in crate::gameplay_transport) fn shoot(
        &self,
        session: GameSessionId,
        spent: &DurableInventoryConsumption,
        record: impl FnOnce() -> bool,
    ) -> bool {
        let Some(mut copies) = self.proven() else {
            return false;
        };
        let drops = copies.next_drop();
        let Some(entry) = copies.sessions.get_mut(&session) else {
            return false;
        };
        let next = entry
            .quiver
            .as_ref()
            .and_then(|held| held.after_shot(spent));
        let (Some(next), Some(state_revision)) = (next, spent.state_revision.checked_add(1)) else {
            return false;
        };
        if !record() {
            return false;
        }
        let since = Instant::now();
        entry.drops = drops;
        if let Some(gear) = entry.gear.as_mut() {
            gear.quiver = next.clone();
            gear.since = since;
        }
        entry.quiver = Some(next);
        entry.shots.0.insert(
            spent.item_instance_id,
            Left {
                quantity: spent.quantity_after,
                state_revision,
                since,
            },
        );
        true
    }

    /// The entries of a stored read of the worn quivers after the unsaved shots.
    pub(in crate::gameplay_transport) fn after_shots(
        &self,
        session: GameSessionId,
        mut entries: Vec<EquippedItem>,
    ) -> Vec<EquippedItem> {
        if let Some(copies) = self.lock()
            && let Some(entry) = copies.sessions.get(&session)
        {
            entry.shots.settle(&mut entries);
        }
        entries
    }

    /// The worn quiver `container` with its stacks after the unsaved shots, newest first as every
    /// view of a container. Absent when the copy does not hold it.
    pub(in crate::gameplay_transport) fn worn_quiver(
        &self,
        session: GameSessionId,
        container: [u8; 16],
    ) -> Option<LoopContainer> {
        let copies = self.proven()?;
        let entry = copies.sessions.get(&session)?;
        let (worn, quiver) = (entry.worn.as_ref()?, entry.quiver.as_ref()?);
        let holder =
            worn.read.equipment().items.iter().find(|item| {
                item.item_instance_id == container && quiver.slots.contains(&item.slot)
            })?;
        let entries = quiver
            .entries
            .iter()
            .filter(|stack| stack.slot == holder.slot)
            .map(|stack| {
                let (parent, placement_ordinal) = *quiver.places.get(&stack.item_instance_id)?;
                (parent == container).then(|| BackpackEntry {
                    placement_ordinal,
                    item: carried(stack),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(LoopContainer {
            container: carried(holder),
            parent: None,
            entries,
            capacity_override: None,
            fluids: Default::default(),
        })
    }

    /// Every shot of `session` is saved and no other can be recorded: a stored command begins
    /// and may put units back.
    pub(in crate::gameplay_transport) fn shots_saved(&self, session: GameSessionId) {
        if let Some(mut copies) = self.lock() {
            let drops = copies.next_drop();
            if let Some(entry) = copies.sessions.get_mut(&session)
                && !entry.shots.0.is_empty()
            {
                entry.shots.0.clear();
                entry.drops = drops;
                if let Some(gear) = entry.gear.as_mut() {
                    gear.since = Instant::now();
                }
            }
        }
    }
}
