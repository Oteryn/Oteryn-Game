//! Core part of `gameplay_transport::quest_admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::arena::{ArenaAction, ArenaDisposition, ArenaResult};

/// One admitted session's quest state (QUEST-STATE-0 §5.4, §7).
#[derive(Debug)]
pub struct QuestSession {
    pub map_marks_world: Option<crate::foundation::WorldId>,
    pub map_marks: Vec<oteryn_protocol_oteryn::quest_log::QuestMapMark>,
    /// `None`: the load failed or exceeded a bound; quest actions fail closed.
    pub copy: Option<crate::durability::quest_state::QuestStateCopy>,
    /// Whether this session already reported an absent progression binding.
    pub experience_deferred: bool,
    /// Monotonic copy revision, consumed by the journal connection.
    pub version: u64,
    /// When the pending obligations may be requested again after a failed attempt.
    pub retry_at: Option<std::time::Instant>,
    pub seasons: super::quest_log_source::SeasonalJournal,
}

impl QuestSession {
    pub fn publish_arena_journal(&mut self, action: ArenaAction, result: &ArenaResult) {
        let paid_rank =
            if action == ArenaAction::Enter && result.disposition == ArenaDisposition::Applied {
                result.state.active_rank
            } else {
                0
            };
        self.publish_arena_progress(paid_rank, result.state.completed_rank);
    }

    pub fn publish_arena_progress(&mut self, paid_rank: u8, completed_rank: u8) {
        if self
            .copy
            .as_mut()
            .is_some_and(|copy| copy.observe_arena_journal(paid_rank, completed_rank))
        {
            if let Some(version) = self.version.checked_add(1) {
                self.version = version;
            } else {
                self.copy = None;
            }
        }
    }
}

impl QuestSession {
    pub fn replace_copy(
        &mut self,
        mut copy: Option<crate::durability::quest_state::QuestStateCopy>,
    ) {
        if let (Some(next), Some(previous)) = (&mut copy, &self.copy) {
            next.retain_arena_journal(previous);
        }
        // Exhaustion fails this session closed; never reuse an observed version.
        self.copy = self.version.checked_add(1).and_then(|version| {
            self.version = version;
            copy
        });
    }
}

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
