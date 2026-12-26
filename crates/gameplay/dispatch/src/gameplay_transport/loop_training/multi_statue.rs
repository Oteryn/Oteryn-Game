use super::{AdmittedSession, ComposedFreshAdmission};
use crate::gameplay_transport::connection::UseOutcome;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn offer_multi_training(
        &self,
        admitted: AdmittedSession,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let actor = admitted.runtime_actor?;
        let adjacent = self
            .multi_training_statue_in_reach(admitted, target)
            .await?;
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        if !adjacent {
            return Some(outcome(UseDisposition::TooFar));
        }
        let (Some(controller), Some(item_fence), Some(premium)) = (
            admitted.controller,
            admitted.item_fence,
            self.premium_coordinator,
        ) else {
            return Some(UseOutcome::rejected());
        };
        if self.training_context().is_none()
            || item_fence.game_session_id != admitted.game_session_id
            || item_fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return Some(UseOutcome::rejected());
        }
        let current = premium
            .with_premium_gate(controller.account_id, |status, _| {
                Box::pin(
                    async move { matches!(status, crate::domain::premium::PremiumStatus::Current) },
                )
            })
            .await
            .ok()?;
        if !current {
            return Some(outcome(UseDisposition::RequirementNotMet));
        }
        let fence = self.training_fence(item_fence).await?;
        let pvp = self
            .root
            .read_pvp_state(self.character, self.holder, fence)
            .await
            .ok()?;
        if pvp.is_some_and(|state| {
            let clock = state.readmission_clock;
            clock.pz_until.is_some_and(|until| until > clock.sampled_at)
        }) {
            return Some(outcome(UseDisposition::PzBlocked));
        }
        if !self
            .multi_training_statue_in_reach(admitted, target)
            .await?
        {
            return Some(outcome(UseDisposition::TooFar));
        }
        let states = self.states.spell_states.lock().await;
        Some(outcome(
            if crate::gameplay_transport::pvp_live::pz_blocked(
                &states,
                actor,
                admitted.game_session_id,
                self.owner_now(),
            ) {
                UseDisposition::PzBlocked
            } else {
                UseDisposition::MultiOfflineTraining
            },
        ))
    }
}
