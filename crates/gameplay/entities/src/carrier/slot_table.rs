//! The carrier's slots and the sector index of the positions they hold.
//!
//! An actor's position exists only inside its slot, and about 150 sites write slots, so no site
//! keeps the index: this table is the only way to a mutable slot. [`IndexMut::index_mut`] files
//! the slot it handed out before and marks the new one open, and every query adds the open slot
//! to its candidates. A query names candidates only; its caller decides on the slot itself, so a
//! candidate can be superfluous but never missing.
use super::{
    LocalPosition, MovementLocalPosition, PreProductionPositionContext, Slot, VersionedPosition,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::{Deref, Index, IndexMut};
use std::slice::SliceIndex;

/// 16 x 16 cells over every floor (crystalserver `SECTOR_SIZE`, `MapSector::creature_list`).
const SECTOR_SHIFT: u32 = 4;

fn sector(x: i32, y: i32) -> (i32, i32) {
    (x >> SECTOR_SHIFT, y >> SECTOR_SHIFT)
}

/// Whether `at` lies at most `reach` tiles from `centre` on both axes, on any floor.
pub(super) fn within(centre: MovementLocalPosition, reach: u32, x: i32, y: i32) -> bool {
    centre.x.abs_diff(x) <= reach && centre.y.abs_diff(y) <= reach
}

#[derive(Clone)]
pub struct SlotTable {
    slots: Box<[Slot]>,
    /// `(sector x, sector y, slot)` of every filed slot with a position.
    members: BTreeSet<(i32, i32, u32)>,
    /// The sector each such slot is filed under.
    filed: BTreeMap<u32, (i32, i32)>,
    /// Slots a cell cannot decide: occupied without a position, reserved for a familiar, with a
    /// pending relocation into another cell, positioned under another context than `context`, or
    /// holding a position of another actor. Cell and census reads refuse on some of them
    /// wherever they stand, so those reads always include them.
    undecided: BTreeSet<u32>,
    /// The context of the first position filed; in production the one the Content pin fixes.
    context: Option<PreProductionPositionContext>,
    /// The slot last handed out mutably. Its entries above can be out of date.
    open: Option<u32>,
    /// Tests only: answer every query with all slots, as the scans before this index did.
    #[cfg(test)]
    pub(super) scan_all: bool,
}

impl SlotTable {
    pub(super) fn new(slots: Box<[Slot]>) -> Self {
        let mut table = Self {
            slots,
            members: BTreeSet::new(),
            filed: BTreeMap::new(),
            undecided: BTreeSet::new(),
            context: None,
            open: None,
            #[cfg(test)]
            scan_all: false,
        };
        for slot in (0_u32..).take(table.slots.len()) {
            table.file(slot);
        }
        table
    }

    fn file(&mut self, index: u32) {
        let Some(slot) = self.slots.get(index as usize) else {
            return;
        };
        let (position, generation, unknown): (Option<&VersionedPosition>, u64, bool) = match slot {
            Slot::Occupied {
                generation,
                position,
                spell_combat,
                ..
            }
            | Slot::CreatureOccupied {
                generation,
                position,
                spell_combat,
                ..
            } => (
                position.as_ref(),
                *generation,
                position.is_none()
                    || spell_combat
                        .pending_owner
                        .as_ref()
                        .is_some_and(|reservation| reservation.destination().is_some()),
            ),
            Slot::NpcOccupied {
                generation,
                position,
                ..
            } => (Some(position), *generation, false),
            Slot::CreatureReserved { generation, .. } => (None, *generation, true),
            Slot::VacantReusable { generation, .. } | Slot::Exhausted { generation } => {
                (None, *generation, false)
            }
        };
        let to = position.map(|held| sector(held.position.x, held.position.y));
        let undecided = unknown
            || position.is_some_and(|held| {
                *self.context.get_or_insert(held.context) != held.context
                    || held.actor_local_id.0.checked_sub(1) != Some(index)
                    || held.actor_local_generation.0 != generation
            });
        let from = match to {
            Some(to) => self.filed.insert(index, to),
            None => self.filed.remove(&index),
        };
        if from != to {
            if let Some((x, y)) = from {
                self.members.remove(&(x, y, index));
            }
            if let Some((x, y)) = to {
                self.members.insert((x, y, index));
            }
        }
        if undecided {
            self.undecided.insert(index);
        } else {
            self.undecided.remove(&index);
        }
    }

    /// Every slot of the sectors that hold a cell within `reach` of `centre`, and the open slot.
    fn sectors(&self, centre: MovementLocalPosition, reach: u32) -> Vec<u32> {
        let (west, north) = sector(
            centre.x.saturating_sub_unsigned(reach),
            centre.y.saturating_sub_unsigned(reach),
        );
        let (east, south) = sector(
            centre.x.saturating_add_unsigned(reach),
            centre.y.saturating_add_unsigned(reach),
        );
        (west..=east)
            .flat_map(|x| self.members.range((x, north, 0)..=(x, south, u32::MAX)))
            .map(|&(_, _, index)| index)
            .chain(self.open)
            .collect()
    }

    /// The slots whose position can lie within `reach` of `centre`, in slot order.
    pub(super) fn near(&self, centre: MovementLocalPosition, reach: u32) -> Vec<u32> {
        in_slot_order(self.sectors(centre, reach))
    }

    /// [`Self::near`] plus every slot whose place does not decide it, in slot order: all that a
    /// read under `context` of the cells within `reach` of `centre` can depend on.
    pub(super) fn deciding(
        &self,
        centre: MovementLocalPosition,
        reach: u32,
        context: PreProductionPositionContext,
    ) -> Vec<u32> {
        let all = self.context.is_some_and(|filed| filed != context);
        #[cfg(test)]
        let all = all || self.scan_all;
        if all {
            return (0_u32..).take(self.slots.len()).collect();
        }
        let mut slots = self.sectors(centre, reach);
        slots.extend(&self.undecided);
        in_slot_order(slots)
    }

    /// The slots of [`Self::deciding`] for the one cell `cell`.
    pub(super) fn deciding_cell(
        &self,
        cell: LocalPosition,
        context: PreProductionPositionContext,
    ) -> impl Iterator<Item = (usize, &Slot)> {
        let centre = MovementLocalPosition {
            x: cell.x,
            y: cell.y,
            floor: cell.floor,
        };
        self.deciding(centre, 0, context)
            .into_iter()
            .filter_map(move |index| {
                let index = index as usize;
                Some((index, self.slots.get(index)?))
            })
    }
}

fn in_slot_order(mut slots: Vec<u32>) -> Vec<u32> {
    slots.sort_unstable();
    slots.dedup();
    slots
}

impl Deref for SlotTable {
    type Target = [Slot];

    fn deref(&self) -> &[Slot] {
        &self.slots
    }
}

impl<I: SliceIndex<[Slot]>> Index<I> for SlotTable {
    type Output = I::Output;

    fn index(&self, index: I) -> &Self::Output {
        &self.slots[index]
    }
}

// There is no other mutable access: a `DerefMut`, `iter_mut` or `get_mut` would leave the index.
impl IndexMut<usize> for SlotTable {
    fn index_mut(&mut self, index: usize) -> &mut Slot {
        let next = u32::try_from(index).ok();
        if self.open != next {
            if let Some(open) = self.open {
                self.file(open);
            }
            self.open = next;
        }
        &mut self.slots[index]
    }
}

// The index is derived from the slots, so only the slots are compared and printed.
impl PartialEq for SlotTable {
    fn eq(&self, other: &Self) -> bool {
        self.slots == other.slots
    }
}

impl Eq for SlotTable {}

impl fmt::Debug for SlotTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.slots, f)
    }
}
