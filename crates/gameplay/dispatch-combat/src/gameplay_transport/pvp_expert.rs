//! Session-owned expert fight modes. World and skull facts always come from fenced SQL reads.

use crate::durability::DurabilityError;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_combat_rules::pvp::ExpertMode as RuleMode;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::pvp_expert::ExpertFightModes;
use oteryn_protocol_oteryn::pvp_expert::ExpertMode;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

pub fn effective_mode(mode: ExpertMode, black: bool) -> RuleMode {
    match mode {
        ExpertMode::Dove => RuleMode::Dove,
        ExpertMode::WhiteHand => RuleMode::WhiteHand,
        ExpertMode::YellowHand => RuleMode::YellowHand,
        ExpertMode::RedFist if black => RuleMode::Dove,
        ExpertMode::RedFist => RuleMode::RedFist,
    }
}

pub fn root_refusal(error: &DurabilityError) -> RefusalDetail {
    if error.is_holder_unavailable() || matches!(error, DurabilityError::RootPassDeadlineExceeded) {
        RefusalDetail::Busy
    } else {
        RefusalDetail::Unavailable
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn set_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        self.set_expert_fight_modes_with_refusal(actor, session, command_id, modes)
            .await
            .map(|outcome| outcome.unwrap_or(AttackIntentDisposition::Rejected))
    }

    pub async fn set_expert_fight_modes_with_refusal(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<Result<AttackIntentDisposition, RefusalDetail>, DurabilityError> {
        let permit = match self.host.try_spell_lane_permit().await.checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(permit) => permit,
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return Err(DurabilityError::RootNotReady);
            }
            crate::durability::CheckoutOutcome::Failed(error) => return Err(error),
        };
        self.host
            .publish_expert_modes(actor, session, command_id, Some(modes), &permit)
            .await
            .map(|r| r.map(|_| AttackIntentDisposition::Ok))
    }

    pub async fn observe_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<ExpertFightModes> {
        let permit = self.host.optional_spell_lane_permit().await?;
        self.host
            .publish_expert_modes(actor, session, 1, None, &permit)
            .await
            .ok()?
            .ok()
    }
}
