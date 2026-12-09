//! Successful key openings exposed without introducing another door-state owner.
use super::{DoorBook, DoorUse, Ordering};

/// An opening produced only by a successful native key-door transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyDoorOpening {
    placement_key: u64,
    key_number: u16,
    revision: u64,
}

impl KeyDoorOpening {
    pub(super) const fn new(placement_key: u64, key_number: u16, revision: u64) -> Self {
        Self {
            placement_key,
            key_number,
            revision,
        }
    }

    pub const fn can_rollback(self) -> bool {
        self.revision < u64::MAX >> 2
    }

    /// Native bundle placement key; no coordinate conversion is implied.
    pub const fn placement_key(self) -> u64 {
        self.placement_key
    }
    /// The key action number the native door actually accepted.
    pub const fn key_number(self) -> u16 {
        self.key_number
    }
    /// The new revision of this successful opening.
    pub const fn revision(self) -> u64 {
        self.revision
    }
}

impl DoorBook {
    /// Apply the existing key rules and expose an opening observation.
    /// Refusals, stale attempts and locking never produce an observation.
    pub fn use_key_observed(
        &self,
        key: u64,
        expected_revision: u64,
        action: u16,
    ) -> (Option<DoorUse>, Option<KeyDoorOpening>) {
        self.use_key_with_opening(key, expected_revision, action, |_| true)
    }

    /// Authorize the exact opening while the previous door state is still live.
    pub fn use_key_with_opening(
        &self,
        key: u64,
        expected_revision: u64,
        action: u16,
        before_open: impl FnOnce(KeyDoorOpening) -> bool,
    ) -> (Option<DoorUse>, Option<KeyDoorOpening>) {
        let outcome = self.use_key_if(key, expected_revision, action, before_open);
        let opening = match outcome {
            Some(DoorUse::Toggled {
                open: true,
                revision,
            }) => Some(KeyDoorOpening {
                placement_key: key,
                key_number: action,
                revision,
            }),
            _ => None,
        };
        (outcome, opening)
    }

    /// Close only the opening this command produced. Advance the revision so
    /// a client that already saw the open pose also sees the correction.
    pub fn rollback_key_opening(&self, opening: KeyDoorOpening) {
        let Some(door) = self.find(opening.placement_key) else {
            return;
        };
        if opening.can_rollback()
            && door.action == Some(opening.key_number)
            && door
                .state
                .compare_exchange(
                    (opening.revision << 2) | 1,
                    ((opening.revision + 1) << 2) | 2,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
        {
            self.version.fetch_add(1, Ordering::AcqRel);
        }
    }
}
