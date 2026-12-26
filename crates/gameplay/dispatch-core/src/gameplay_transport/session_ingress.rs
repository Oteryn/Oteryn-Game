//! The receipts that a session's outstanding commands retain.
pub mod pending_use;

/// Once a writer may have committed, only that owner's receipt can settle an
/// interrupted delivery. A failed guard on a later turn is no such proof.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum WriteState {
    #[default]
    NotIssued,
    IssuedUnknown,
    Committed,
}
