//! Core part of `gameplay_transport::quest_admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use crate::foundation::GameSessionId;

impl AdmissionOwners<'_, '_, '_> {
    /// The gameplay fence of `session` from current durable reads; its expected revision is
    /// replaced by the revision slot's cursor at commit. `Ok(None)` when the session is proven
    /// terminal or absent; `Err` when a read failed, which proves nothing.
    pub async fn current_quest_fence(
        &self,
        session: GameSessionId,
    ) -> Result<Option<crate::durability::character_progression::CurrentCharacterGameplayFence>, ()>
    {
        self.current_quest_fence_durable(session)
            .await
            .map_err(|_| ())
    }

    /// The same fence as of one snapshot, for a projection that writes nothing.
    pub async fn observed_quest_fence(
        &self,
        session: GameSessionId,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        crate::durability::DurabilityError,
    > {
        self.root
            .observe_current_gameplay_fence(self.character, session, true)
            .await
            .map_err(quest_fence_error)
    }

    /// Preserve the acquisition error for command callers that retry only a busy holder.
    pub async fn current_quest_fence_durable(
        &self,
        session: GameSessionId,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        crate::durability::DurabilityError,
    > {
        self.root
            .read_current_gameplay_fence(self.character, session)
            .await
            .map_err(quest_fence_error)
    }
}

fn quest_fence_error(
    error: crate::durability::character_authority::CharacterAuthorityError,
) -> crate::durability::DurabilityError {
    use crate::durability::{DurabilityError, character_authority::CharacterAuthorityError};
    match error {
        CharacterAuthorityError::Unavailable(error) => error,
        CharacterAuthorityError::Rejected
        | CharacterAuthorityError::Conflict
        | CharacterAuthorityError::NameUnavailable => DurabilityError::CommitRejected,
    }
}
