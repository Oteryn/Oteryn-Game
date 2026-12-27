//! Prey of `oteryn-gameplay-dispatch-progression` as the other features use it.
use super::task_board::host::{
    AdmissionRetryBudget, AdmittedSession, ComposedFreshAdmission, GuildReply,
    PendingKillSettlement,
};
use crate::combat::{CombatDeathRewardLootError, CommittedCorpseLoot};
use crate::durability::character_progression::{
    CharacterProgressionError as Error, CurrentCharacterGameplayFence,
};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::prey::PreyCatalogue;
use crate::foundation::GameSessionId;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::prey::damage;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::prey::{
    PreyActivity, PreyWireResult, command_occurrence, offered, refusal_detail,
};
use oteryn_protocol_oteryn::prey as wire;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn read_house_admission_prey(
        &self,
        admitted: &AdmittedSession,
    ) -> Result<Option<(wire::Reply, [bool; 3])>, Error> {
        self.progression().read_house_admission_prey(admitted).await
    }

    pub(super) fn prey_catalogue(&self) -> Option<PreyCatalogue> {
        self.progression().prey_catalogue()
    }

    #[cfg(test)]
    pub(super) async fn prey_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> GuildReply {
        self.progression().prey_wire(admitted, id, payload).await
    }

    pub(super) async fn prey_wire_detailed(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> PreyWireResult {
        self.progression()
            .prey_wire_detailed(admitted, id, payload)
            .await
    }

    #[cfg(test)]
    pub(super) async fn deliver_prey_expansion(
        &self,
        admitted: AdmittedSession,
        delivery: crate::durability::prey::PreyStoreDelivery,
    ) -> Option<crate::durability::store::DeliveryReceipt> {
        self.progression()
            .deliver_prey_expansion(admitted, delivery)
            .await
    }

    pub(super) async fn deliver_prey_store(
        &self,
        admitted: AdmittedSession,
        delivery: crate::durability::prey::PreyStoreDelivery,
        slot_purchase: Option<[u8; 16]>,
    ) -> Option<crate::durability::store::DeliveryReceipt> {
        self.progression()
            .deliver_prey_store(admitted, delivery, slot_purchase)
            .await
    }

    pub(super) async fn prepare_admission_prey(
        &self,
        admitted: AdmittedSession,
        budget: Option<&super::task_board::host::AdmissionRetryBudget<'_>>,
    ) -> Result<Option<(wire::Reply, [bool; 3])>, super::task_board::host::AdmissionRefusal> {
        self.progression()
            .prepare_admission_prey(admitted, budget)
            .await
    }

    #[cfg(test)]
    pub(super) async fn admit_prey(&self, admitted: AdmittedSession) -> bool {
        self.progression().admit_prey(admitted).await
    }

    pub(super) async fn admit_prey_or_defer(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), super::task_board::host::AdmissionRefusal> {
        self.progression().admit_prey_or_defer(admitted).await
    }

    pub(super) async fn run_deferred_prey_load(&self) {
        self.progression().run_deferred_prey_load().await
    }

    pub(super) async fn admit_prey_with_budget(
        &self,
        admitted: AdmittedSession,
        budget: Option<&super::task_board::host::AdmissionRetryBudget<'_>>,
    ) -> Result<(), super::task_board::host::AdmissionRefusal> {
        self.progression()
            .admit_prey_with_budget(admitted, budget)
            .await
    }

    pub(in crate::gameplay_transport) async fn credit_prey_kill(
        &self,
        entry: &PendingKillSettlement,
        loot: Option<&Result<Option<CommittedCorpseLoot>, CombatDeathRewardLootError>>,
        revision: &mut RevisionSlot,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(), Error> {
        self.progression()
            .credit_prey_kill(entry, loot, revision, fence)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn flush_prey(&self, session: GameSessionId) -> bool {
        self.progression().flush_prey(session).await
    }

    pub(in crate::gameplay_transport) async fn flush_prey_with_budget(
        &self,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> bool {
        self.progression()
            .flush_prey_with_budget(session, budget)
            .await
    }

    pub(in crate::gameplay_transport) async fn flush_prey_under_lane_with_budget(
        &self,
        session: GameSessionId,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        budget: &AdmissionRetryBudget<'_>,
    ) -> bool {
        self.progression()
            .flush_prey_under_lane_with_budget(session, permit, budget)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn prey_available(&self) -> bool {
            false
        }
        fn prey_command_detailed(
            &self,
            _: $crate::gameplay_transport::connection::AdmittedSession,
            _: u64,
            _: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::prey::PreyWireResult> {
            async { Ok($crate::gameplay_transport::guild_intent::GuildReply::Rejected) }
        }
        #[cfg(test)]
        fn prey_command(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async move {
                self.prey_command_detailed(admitted, id, payload)
                    .await
                    .unwrap_or($crate::gameplay_transport::guild_intent::GuildReply::Rejected)
            }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn prey_available(&self) -> bool {
            self.prey_catalogue().is_some()
        }
        async fn prey_command_detailed(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> crate::gameplay_transport::prey::PreyWireResult {
            self.prey_wire_detailed(admitted, id, payload).await
        }
    };
}
pub(super) use composed_methods;
