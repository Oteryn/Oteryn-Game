//! Core part of `gameplay_transport::character_gameplay_fence`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{GameSessionId, GameSessionState};

pub async fn current(
    admission: &AdmissionOwners<'_, '_, '_>,
    session_id: GameSessionId,
    reconnectable: bool,
) -> Option<CurrentCharacterGameplayFence> {
    current_once(admission, session_id, reconnectable)
        .await
        .ok()
        .flatten()
}

/// One durable read attempt with non-blocking holder acquisition. Callers retain a busy
/// error until their runtime guards are dropped, then retry without weakening fences.
pub async fn current_once(
    admission: &AdmissionOwners<'_, '_, '_>,
    session_id: GameSessionId,
    reconnectable: bool,
) -> Result<Option<CurrentCharacterGameplayFence>, crate::durability::DurabilityError> {
    match admission
        .root
        .read_gameplay_fence_matching(admission.character, session_id, move |session| {
            session.session_state() == GameSessionState::Active
                || (reconnectable && session.session_state() == GameSessionState::Reconnectable)
        })
        .await
    {
        Ok(fence) => Ok(fence),
        Err(crate::durability::character_authority::CharacterAuthorityError::Unavailable(
            error,
        )) => Err(error),
        Err(_) => Ok(None),
    }
}
