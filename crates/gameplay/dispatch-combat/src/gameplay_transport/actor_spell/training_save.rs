//! Actual actor-end/checkpoint D151 save. Unknown outcomes retain the original
//! occurrence in the player's existing state and reconcile before new attempts.

use crate::durability::DurabilityError;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::character_progression::CharacterProgressionError;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TRAINING_READBACK_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub fn character_read_error(error: CharacterAuthorityError) -> DurabilityError {
    match error {
        CharacterAuthorityError::Unavailable(error) => error,
        CharacterAuthorityError::Rejected
        | CharacterAuthorityError::Conflict
        | CharacterAuthorityError::NameUnavailable => DurabilityError::CommitRejected,
    }
}

pub fn progression_read_error(error: CharacterProgressionError) -> DurabilityError {
    match error {
        CharacterProgressionError::Unavailable(error) => error,
        _ => DurabilityError::CommitRejected,
    }
}
