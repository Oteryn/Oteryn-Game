//! Server-owned eligible-time sampling. The spell lane serializes equipment moves,
//! checkpoints and release; no client command or capability advances these clocks.
use super::task_board::host::ComposedFreshAdmission;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
#[cfg(test)]
use crate::durability::imbuement::ImbuementCheckpoint;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementCheckpointFailure;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementClock;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::{
    FightSource, ImbuementAvailability,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::LiveWeightOwner;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement_clock::FAIL_NEXT_WORN_IMBUEMENT_READ;

impl<'a> LiveWeightOwner<'a> for ComposedFreshAdmission<'a, '_, '_> {
    fn live_premium(
        &self,
    ) -> Option<&'a super::spell_premium_coordinator::SpellPremiumCoordinator> {
        self.premium_coordinator
    }

    fn live_imbuements(&self, session: Option<GameSessionId>) -> ImbuementAvailability {
        self.imbuement_availability(session)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn imbuement_availability(
        &self,
        session: Option<GameSessionId>,
    ) -> ImbuementAvailability {
        self.owners.imbuement_availability(session)
    }

    pub(super) fn imbuement_fence_scope(
        states: &super::task_board::host::ChannelSpellStates,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Option<bool> {
        super::AdmissionOwners::imbuement_fence_scope(states, runtime, actor, fence)
    }

    #[cfg(test)]
    pub(super) async fn checkpoint_imbuement_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) -> bool {
        self.progression()
            .checkpoint_imbuement_equipment(actor, session, fence)
            .await
    }

    pub(super) async fn checkpoint_imbuement_equipment_with_snapshot(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(), ImbuementCheckpointFailure> {
        self.progression()
            .checkpoint_imbuement_equipment_with_snapshot(actor, session, fence)
            .await
    }
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) fn seed_pending_imbuement_for_test(
        &self,
        session: GameSessionId,
        pending: ImbuementCheckpoint,
    ) {
        self.progression()
            .seed_pending_imbuement_for_test(session, pending);
    }
}
