//! Core part of `gameplay_transport::composed_admission::achievements`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::ConnectionIdentifiers;
use super::*;
use crate::durability::account_achievement::AccountAchievementReadError;
use crate::durability::account_achievement::EarnedAchievement;

pub async fn read_achievement_page(
    budget: &AdmissionRetryBudget<'_>,
    mut read: impl AsyncFnMut() -> Result<Vec<EarnedAchievement>, AccountAchievementReadError>,
) -> Result<Vec<EarnedAchievement>, AccountAchievementReadError> {
    loop {
        match read().await {
            Err(AccountAchievementReadError::Unavailable(error))
                if error.is_holder_unavailable()
                    && budget.retries_holder_until_deadline().await =>
            {
                continue;
            }
            result => return result,
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn achievement_notice_session_current(&self, admitted: AdmittedSession) -> bool {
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
        let Ok(current) = FreshAdmissionStore::from_root(self.root.clone())
            .observe_current_session(admitted.game_session_id)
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
        // A player in a House is held there and not on the Channel map.
        let runtime = self.runtime.lock().await;
        runtime
            .player_control_facts(actor, admitted.game_session_id)
            .or_else(|_| runtime.house_player_control_facts(actor, admitted.game_session_id))
            .is_ok_and(|facts| facts.control_loss.is_none())
    }

    pub async fn observe_account_achievement_notices(
        &self,
        account_id: [u8; 16],
    ) -> Option<oteryn_protocol_oteryn::achievement_notices::AchievementWatermark> {
        let limit = self.achievements.len().saturating_add(1);
        let facts = self
            .root
            .read_account_achievements(self.character, account_id, limit)
            .await
            .ok()?;
        achievement_watermark(self.achievements, &facts)
    }

    pub async fn query_account_achievements(
        &self,
        request: AccountAchievementsRequest,
    ) -> AccountAchievementsReply {
        let limit = self.achievements.len().saturating_add(1);
        let budget = AdmissionRetryBudget::for_command(self.root);
        match read_achievement_page(&budget, async || {
            self.root
                .read_account_achievements(self.character, request.account_id, limit)
                .await
        })
        .await
        {
            Ok(facts) => {
                account_achievements_reply(self.achievements, &facts, &request, &mut operator_event)
            }
            Err(_) => AccountAchievementsReply::Rejected,
        }
    }
}
