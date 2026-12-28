//! Quest admission/refresh orchestration; existing durability owners serialize every write.

use super::{ComposedFreshAdmission, GameSessionId};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::quest_admission::QuestSession;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn reload_quest_copy(&self, session: GameSessionId) {
        self.quests().reload_quest_copy(session).await;
    }

    pub(super) async fn restore_quest_copy(&self, session: GameSessionId) {
        self.quests().restore_quest_copy(session).await;
    }

    pub(super) async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        self.quests().refresh_quest_session(session, insert).await;
    }

    pub(super) async fn recover_quest_session(&self, session: GameSessionId) {
        self.quests().recover_quest_session(session).await;
    }

    pub(super) async fn current_quest_fence_within(
        &self,
        budget: &super::AdmissionRetryBudget<'_>,
        session: GameSessionId,
    ) -> Result<Option<crate::durability::character_progression::CurrentCharacterGameplayFence>, ()>
    {
        self.quests()
            .current_quest_fence_within(budget, session)
            .await
    }
}

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_admission::test_pause;
