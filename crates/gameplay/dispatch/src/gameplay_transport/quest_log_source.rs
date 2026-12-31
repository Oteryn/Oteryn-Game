//! Read the admitted copy; save-scope refresh reuses the canonical durability reader.

use super::quest_log::QuestLogObservation;
use super::{ComposedFreshAdmission, ExactActorRef, GameSessionId};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn recover_quest_progress_notice(
        &self,
        session: GameSessionId,
        receipt: &crate::durability::quest_state::CommittedQuestTransition,
    ) {
        self.quests()
            .recover_quest_progress_notice(session, receipt);
    }

    pub(super) async fn quest_tracker_preference(
        &self,
        admitted: super::connection::AdmittedSession,
        mission_tracking: bool,
        selection: Option<Vec<crate::durability::quest_tracker::QuestTrackerEntry>>,
    ) -> Result<
        Option<Vec<crate::durability::quest_tracker::QuestTrackerEntry>>,
        crate::durability::DurabilityError,
    > {
        self.quests()
            .quest_tracker_preference(admitted, mission_tracking, selection)
            .await
    }

    pub(super) async fn quest_log_observation(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        since: Option<u64>,
    ) -> QuestLogObservation {
        self.quests()
            .quest_log_observation(actor, session, since)
            .await
    }
}
