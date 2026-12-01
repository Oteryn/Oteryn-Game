use super::*;
use oteryn_gameplay_dispatch_composedadm::achievements;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn observe_current_achievement_facts(
        &self,
        admitted: AdmittedSession,
    ) -> Option<connection::AchievementNoticeObservation> {
        achievements::observe_current_achievement_facts(
            self.root,
            self.character,
            self.achievements,
            admitted,
            async |admitted| self.achievement_notice_session_current(admitted).await,
        )
        .await
    }

    async fn achievement_notice_session_current(&self, admitted: AdmittedSession) -> bool {
        let (Some(controller), Some(actor), Some(expected)) = (
            admitted.controller,
            admitted.runtime_actor,
            admitted.item_fence,
        ) else {
            return false;
        };
        if expected.game_session_id != admitted.game_session_id
            || expected.connection_generation.get() != admitted.continuity.connection_generation
        {
            return false;
        }
        let Ok((current, _)) = FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(admitted.game_session_id)
            .await
        else {
            return false;
        };
        if current.session_state() != GameSessionState::Active
            || current.current_transport() != Some(controller.transport)
            || item_fence_of(current) != Some(expected)
        {
            return false;
        }
        self.runtime
            .lock()
            .await
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
    }

    pub(in crate::gameplay_transport) async fn observe_account_achievement_notices(
        &self,
        account_id: [u8; 16],
    ) -> Option<oteryn_protocol_oteryn::achievement_notices::AchievementWatermark> {
        achievements::observe_account_achievement_notices(
            self.root,
            self.character,
            self.achievements,
            account_id,
        )
        .await
    }

    pub(in crate::gameplay_transport) async fn query_account_achievements(
        &self,
        request: AccountAchievementsRequest,
    ) -> AccountAchievementsReply {
        achievements::query_account_achievements(
            self.root,
            self.character,
            self.achievements,
            request,
            &mut operator_event,
        )
        .await
    }
}
