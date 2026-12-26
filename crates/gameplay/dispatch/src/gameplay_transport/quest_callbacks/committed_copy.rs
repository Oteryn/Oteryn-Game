//! Reuse questl2b be6626b4: the next command observes a committed world stage.
use super::*;
use crate::durability::quest_state::CommittedQuestTransition;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::committed_copy::{hoard_message, requires_encounter_copy};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn prepare_encounter_quest_copy(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> bool {
        self.quests().prepare_encounter_quest_copy(fence).await
    }

    pub(super) fn apply_committed_quest_copy(
        &self,
        session: GameSessionId,
        fresh: bool,
        committed: &CommittedQuestTransition,
    ) {
        self.quests()
            .apply_committed_quest_copy(session, fresh, committed);
    }
}
