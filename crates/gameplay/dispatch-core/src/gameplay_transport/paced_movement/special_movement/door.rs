//! Core part of `gameplay_transport::paced_movement::special_movement::door`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

/// The most doors one doorway tile carries in a pinned close.
pub const DOORWAY_DOORS: usize = 4;

/// M06-CLOSE: the doorway a committed movement departed, as it read at that commit: its
/// position and the revision of each door on it. A close, immediate or deferred, acts on
/// this identity only; a door toggled since keeps its later state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepartedDoorway {
    pub origin: MovementLocalPosition,
    pub doors: [Option<(u64, u64)>; DOORWAY_DOORS],
}

impl DepartedDoorway {
    pub fn has_door(&self) -> bool {
        self.doors.iter().any(Option::is_some)
    }

    pub fn revision(&self, key: u64) -> Option<u64> {
        self.doors
            .iter()
            .flatten()
            .find(|(door, _)| *door == key)
            .map(|(_, revision)| *revision)
    }
}
