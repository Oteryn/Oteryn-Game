//! Core part of `gameplay_transport::newhaven_arrival`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn travel_recovery_fence(
        &self,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
        stage: &'static str,
    ) -> Option<crate::durability::character_progression::CurrentCharacterGameplayFence> {
        match budget
            .retry_command_guard(async || self.current_quest_fence_durable(session).await)
            .await
        {
            Ok(fence) => fence,
            Err(error) => {
                operator_event(&format!(
                    "event=session_durability_failed stage={stage} kind={}",
                    super::logout::durability_failure_kind(&error)
                ));
                None
            }
        }
    }
}
