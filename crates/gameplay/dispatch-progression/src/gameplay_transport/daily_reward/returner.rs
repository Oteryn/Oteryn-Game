use super::*;
use crate::durability::daily_reward_delivery::ReturnerOutcome;
use crate::gameplay_transport::host::{checkout_outcome, operator_event, park_command};
impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub async fn daily_returner(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        kind: u32,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        daily_content(self)?;
        let fail = |code| {
            if kind == wire::returner::CLAIM {
                refusal(code)
            } else {
                None
            }
        };
        let permit = self.host.optional_spell_lane_permit().await?;
        {
            let runtime = self.runtime.lock().await;
            if runtime
                .player_control_facts(actor, command.game_session_id)
                .is_err()
            {
                return fail(7);
            }
        }
        let claim = if kind == wire::returner::CLAIM {
            Some(wire::returner::decode_claim(payload).ok()?)
        } else {
            None
        };
        if claim.is_some()
            && !self
                .host
                .player_trade_physical(command.game_session_id, None)
        {
            return fail(7);
        }
        let fence = command.item_fence?;
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        match self
            .root
            .daily_returner_reward(self.character, self.holder, fence, command_ref, claim)
            .await
        {
            Ok(ReturnerOutcome::Announcement(reply)) => reply.encode().ok(),
            Ok(ReturnerOutcome::Claim(reply)) => reply.encode().ok(),
            Err(DailyRewardClaimError::AuthorityRejected) => fail(7),
            Err(DailyRewardClaimError::Durability(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            )) => {
                drop(permit);
                if let Some(offer) = claim
                    && matches!(
                        self.root
                            .confirm_returner_reward_claim(
                                self.character,
                                self.holder,
                                fence,
                                command_ref,
                                offer,
                            )
                            .await,
                        Ok(true)
                    )
                {
                    return wire::DailyRewardResult {
                        disposition: 1,
                        transaction_id: Some(offer),
                    }
                    .encode()
                    .ok();
                }
                crate::gameplay_transport::host::record_unresolved();
                fail(5)
            }
            Err(error) => {
                if let DailyRewardClaimError::Durability(error) = &error
                    && let Some(busy) = checkout_outcome(error)
                {
                    // The pass never ran, so nothing was granted: the command repeats later.
                    park_command(busy);
                } else {
                    operator_event(&format!(
                        "event=daily_reward_refused phase=returner error={error:?} command_id={}",
                        command.command_id(),
                    ));
                }
                fail(5)
            }
        }
    }
}
