//! Quest admission/refresh orchestration; existing durability owners serialize every write.

use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::QUEST_OBLIGATION_RETRY;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn reload_quest_copy(&self, session: GameSessionId) {
        let Some(version) = self
            .states
            .quest_sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(&session).map(|entry| entry.version))
        else {
            return;
        };
        let copy = match self.current_quest_fence(session).await {
            Ok(Some(fence)) => self
                .root
                .read_character_quest_state(self.character, fence.character_id)
                .await
                .map(Some)
                .map_err(|_| ()),
            Ok(None) => Ok(None),
            Err(()) => Err(()),
        };
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
            && entry.version == version
        {
            match copy {
                Ok(copy) => entry.replace_copy(copy),
                Err(()) => {
                    entry
                        .retry_at
                        .get_or_insert_with(|| std::time::Instant::now() + QUEST_OBLIGATION_RETRY);
                }
            }
        }
    }

    /// Reload the quest copy of `session` if a quest step was applied to it over a gap. Such a copy
    /// names no revision and serves no death (`QuestStateCopy::apply`).
    pub async fn restore_quest_copy(&self, session: GameSessionId) {
        let gap = self.states.quest_sessions.lock().is_ok_and(|sessions| {
            let copy = sessions.get(&session).and_then(|entry| entry.copy.as_ref());
            copy.is_some_and(|copy| copy.character_revision().is_none())
        });
        if gap {
            self.reload_quest_copy(session).await;
        }
    }

    /// [`Self::current_quest_fence`] for an admission step: a failed read (such as a busy
    /// holder) is retried under `budget` (NODEBOOT-1).
    #[allow(clippy::result_unit_err)]
    pub async fn current_quest_fence_within(
        &self,
        budget: &oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget<'_>,
        session: GameSessionId,
    ) -> Result<Option<crate::durability::character_progression::CurrentCharacterGameplayFence>, ()>
    {
        budget
            .retry_unavailable(async || {
                self.current_quest_fence(session)
                    .await
                    .map_err(|()| oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
            })
            .await
            .map_err(|_| ())
    }
}
