use super::super::{AdmissionRefusal, AdmissionRetryBudget, operator_event};
use super::*;
use crate::durability::daily_reward_delivery::ReturnerOutcome;
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn daily_returner(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        kind: u32,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        self.daily_content()?;
        let fail = |code| {
            if kind == wire::returner::CLAIM {
                refusal(code)
            } else {
                None
            }
        };
        let claim = if kind == wire::returner::CLAIM {
            Some(wire::returner::decode_claim(payload).ok()?)
        } else {
            None
        };
        let fence = command.item_fence?;
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            let permit = self.optional_spell_lane_permit().await?;
            {
                let runtime = self.runtime.lock().await;
                if runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_err()
                {
                    return fail(7);
                }
            }
            if claim.is_some()
                && !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, None)
            {
                return fail(7);
            }
            return match self
                .root
                .daily_returner_reward(
                    self.character,
                    self.holder,
                    fence,
                    CommandRef::new(
                        command.game_session_id,
                        CommandId::new(command.command_id).ok()?,
                    ),
                    claim,
                )
                .await
            {
                Ok(ReturnerOutcome::Announcement(reply)) => reply.encode().ok(),
                Ok(ReturnerOutcome::Claim(reply)) => reply.encode().ok(),
                Err(DailyRewardClaimError::AuthorityRejected) => fail(7),
                Err(error) => {
                    operator_event(&format!(
                        "event=daily_reward_refused phase=returner error={error:?} command_id={}",
                        command.command_id,
                    ));
                    // The pass never ran, so nothing was granted. Wait for the holder without the
                    // lane, then check the session and the trade again.
                    drop(permit);
                    if matches!(&error, DailyRewardClaimError::Durability(error)
                        if error.is_holder_unavailable())
                        && budget
                            .retries_unavailable(AdmissionRefusal::Unavailable)
                            .await
                    {
                        continue;
                    }
                    fail(5)
                }
            };
        }
    }
}
