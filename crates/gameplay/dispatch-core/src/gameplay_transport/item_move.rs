//! Core part of `gameplay_transport::item_move`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::item_loop_move::LoopMoveRefusal;

/// What the loop owner did with one `LoopMove`.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMoveResult {
    Committed,
    /// Temporary snapshot or statement contention.
    Busy,
    /// The holder refused checkout. A partial map pickup resumes from its MINT receipt.
    HolderBusy(super::HolderBusy),
    /// Nothing was written.
    Refused(LoopMoveRefusal),
    /// The Ground cell of a drop or a pickup is out of the actor's reach; nothing was written.
    TooFar,
    /// The write was never attempted or rolled back under brief contention.
    Retry,
    /// Whether it committed is unknown: the replay decides on the resend.
    Unknown,
}
