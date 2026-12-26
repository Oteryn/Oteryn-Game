//! Premium session registrations and the promotion display snapshot captured at login.
use super::*;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::promotion_login::PremiumSessions;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::promotion_login::PromotionSnapshot;

#[path = "promotion_login/house_transfer.rs"]
mod house_transfer;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn admit_promotion(
        &self,
        session: GameSessionId,
        admission_fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
    ) -> Result<(), AdmissionRefusal> {
        use crate::durability::DurabilityError;
        use crate::durability::character_progression::CharacterProgressionError;
        let budget = AdmissionRetryBudget::for_root(&session, self.root);
        let promoted = match budget
            .retry_command_guard(async || {
                // Committed admission already carries the session and lease binding.
                // The promotion transaction rechecks that exact binding before reading.
                let fence = match admission_fence {
                    Some(fence) if fence.game_session_id == session => fence,
                    Some(_) => return Err(DurabilityError::CommitRejected),
                    None => self
                        .current_quest_fence_durable(session)
                        .await?
                        .ok_or(DurabilityError::CommitRejected)?
                        .item_fence(),
                };
                let _slot = self.revision_sequencer.acquire(fence.character_id).await;
                self.root
                    .read_promotion_for_session(self.character, self.holder, fence)
                    .await
                    .map_err(|error| match error {
                        CharacterProgressionError::Unavailable(error) => error,
                        _ => DurabilityError::CommitRejected,
                    })
            })
            .await
        {
            Ok(promoted) => promoted,
            Err(error) if checkout_outcome(&error).is_some() => {
                // Admission already committed. Keep the session when the holder
                // stays busy through the bounded promotion snapshot read.
                operator_event("event=promotion_login_snapshot_unavailable reason=busy_holder");
                return Ok(());
            }
            Err(_) => return Err(AdmissionRefusal::Unavailable),
        };
        let account = self
            .states
            .premium_sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.account_of(session));
        let premium = match (account, self.premium_coordinator) {
            (Some(account), Some(coordinator)) => {
                coordinator.premium_gate(account).await.premium_current()
            }
            _ => false,
        };
        let mut sessions = self
            .states
            .premium_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        sessions.2.insert(session, promoted);
        sessions.1.insert(
            session,
            oteryn_gameplay_progression::promotion::login_projection(promoted, premium),
        );
        Ok(())
    }
}
