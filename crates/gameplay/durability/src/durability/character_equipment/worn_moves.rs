//! The changes of gear that the store does not have yet.
//!
//! An equip that memory answered is saved later. Until then a read of the worn rows shows the
//! gear before it. The revision of the equipment tells such a read: every writer of the worn
//! slots advances it, and only the save of an unsaved change brings the store up to
//! [`WornMoves::revision`].
use super::{EquipmentSnapshot, EquippedItem, MovementEquipmentSnapshot};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default)]
pub struct WornMoves {
    /// The revision of the equipment once every change here is saved.
    revision: u64,
    /// Each item that a change moved, as it is worn now. Absent: it is not worn.
    items: BTreeMap<[u8; 16], Option<EquippedItem>>,
}

impl WornMoves {
    /// Whether the store at this revision of the equipment misses a change of these.
    #[must_use]
    pub const fn ahead_of(&self, revision: u64) -> bool {
        revision < self.revision
    }

    /// Adds the change that leads to `after`. `moved` are the items that it put on or took off.
    pub fn record(&mut self, after: &EquipmentSnapshot, moved: &[[u8; 16]]) {
        self.revision = after.revision;
        for item in moved {
            let worn = after
                .items
                .iter()
                .find(|worn| worn.item_instance_id == *item)
                .cloned();
            self.items.insert(*item, worn);
        }
    }

    /// `read` with every change here. A read that has them all is left as it is.
    #[must_use]
    pub fn settled(&self, mut read: EquipmentSnapshot) -> EquipmentSnapshot {
        if !self.ahead_of(read.revision) {
            return read;
        }
        read.items
            .retain(|worn| !self.items.contains_key(&worn.item_instance_id));
        read.items.extend(self.items.values().flatten().cloned());
        read.items.sort_by_key(|worn| worn.slot);
        read.revision = self.revision;
        read
    }
}

impl MovementEquipmentSnapshot {
    /// This read with the unsaved changes of `moves`. They move no imbued item.
    #[must_use]
    pub fn settled(mut self, moves: &WornMoves) -> Self {
        self.equipment = moves.settled(self.equipment);
        self
    }

    /// The same read of a Character that wears `equipment` now.
    #[must_use]
    pub fn wearing(&self, equipment: EquipmentSnapshot) -> Self {
        Self {
            equipment,
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durability::item_mint::TypedDefinitionRef;

    fn item(tag: u8, slot: u8, state_revision: u64) -> EquippedItem {
        EquippedItem {
            tier: 0,
            slot,
            item_instance_id: [tag; 16],
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: format!("item.{tag}"),
                revision_ref: "1".into(),
            },
            quantity: 1,
            state_revision,
            wear: None,
        }
    }

    fn worn(revision: u64, items: Vec<EquippedItem>) -> EquipmentSnapshot {
        EquipmentSnapshot {
            character: [1; 16],
            content_digest: [2; 32],
            character_revision: 1,
            revision,
            combat_mode: None,
            items,
        }
    }

    /// Helmet 1 is worn. The player puts on armor 2, then helmet 3 in the place of helmet 1.
    fn moves() -> WornMoves {
        let mut moves = WornMoves::default();
        moves.record(&worn(6, vec![item(1, 1, 4), item(2, 4, 9)]), &[[2; 16]]);
        moves.record(
            &worn(7, vec![item(3, 1, 2), item(2, 4, 9)]),
            &[[1; 16], [3; 16]],
        );
        moves
    }

    #[test]
    fn a_read_shows_the_gear_after_the_unsaved_changes() {
        let after = worn(7, vec![item(3, 1, 2), item(2, 4, 9)]);
        let before = worn(5, vec![item(1, 1, 4)]);
        let between = worn(6, vec![item(1, 1, 4), item(2, 4, 9)]);
        assert_eq!(moves().settled(before), after);
        assert_eq!(moves().settled(between), after);
        assert_eq!(moves().settled(after.clone()), after);
    }

    #[test]
    fn a_later_stored_change_is_newer_than_the_saved_ones() {
        let later = worn(8, vec![item(2, 4, 9)]);
        assert_eq!(moves().settled(later.clone()), later);
        assert!(moves().ahead_of(6) && !moves().ahead_of(7));
    }

    #[test]
    fn an_item_that_no_change_moved_stays_as_the_store_has_it() {
        let ring = item(9, 9, 30);
        let read = worn(6, vec![item(1, 1, 4), item(2, 4, 9), ring.clone()]);
        assert!(moves().settled(read).items.contains(&ring));
    }

    #[test]
    fn nothing_unsaved_changes_no_read() {
        let read = worn(0, vec![item(1, 1, 4)]);
        assert_eq!(WornMoves::default().settled(read.clone()), read);
    }
}
