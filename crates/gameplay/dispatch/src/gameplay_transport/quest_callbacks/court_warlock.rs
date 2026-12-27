//! Source boss lever USE uses shared encounter admission and Character cooldowns.
use super::*;
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::durability::item_transfer::CurrentCharacterItemFence;
#[cfg(test)]
use crate::gameplay_transport::encounter_phases::{DoorCall, KillCharge};

#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::court_warlock::{PRE_SOURCE_BOSS_CHARGE, SOURCE_BOSS_COMMIT_ACK_LOST, SOURCE_BOSS_PAID};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::court_warlock::time_in_words;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_herald_source_lever(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_herald_source_lever(actor, command, target)
            .await
    }
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn hold_source_boss_publication(
        &self,
        session: GameSessionId,
    ) -> Box<dyn std::any::Any + Send> {
        self.quests().hold_source_boss_publication(session)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn source_boss_publishing(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().source_boss_publishing(session)
    }

    pub(in crate::gameplay_transport) async fn wait_source_boss_publication(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().wait_source_boss_publication(session).await
    }

    pub(in crate::gameplay_transport) fn source_boss_use_unresolved(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().source_boss_use_unresolved(session)
    }

    pub(in crate::gameplay_transport) async fn reconcile_source_boss(
        &self,
        session: Option<GameSessionId>,
    ) -> bool {
        self.quests().reconcile_source_boss(session).await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn settle_kill_charges(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().settle_kill_charges(session).await
    }

    pub(in crate::gameplay_transport) async fn settle_death_charges(
        &self,
        target: ExactActorRef,
    ) -> Result<(), DurabilityError> {
        self.quests().settle_death_charges(target).await
    }

    #[cfg(test)]
    async fn settle_kill_charge(&self, charge: &KillCharge) -> Result<(), DurabilityError> {
        self.quests().settle_kill_charge(charge).await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn write_kill_charge(
        &self,
        charge: &KillCharge,
        fence: CurrentCharacterItemFence,
    ) -> Result<(), DurabilityError> {
        self.quests().write_kill_charge(charge, fence).await
    }

    pub(in crate::gameplay_transport) async fn settle_door_calls(&self, session: GameSessionId) {
        self.quests().settle_door_calls(session).await;
    }

    pub(in crate::gameplay_transport) async fn end_door_calls(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests().end_door_calls(session).await
    }

    #[cfg(test)]
    async fn close_door_call(&self, call: &DoorCall) {
        self.quests().close_door_call(call).await;
    }

    #[cfg(test)]
    async fn answer_door(&self, call: &DoorCall, admitted: bool) -> Option<Option<&'static str>> {
        self.quests().answer_door(call, admitted).await
    }
}
