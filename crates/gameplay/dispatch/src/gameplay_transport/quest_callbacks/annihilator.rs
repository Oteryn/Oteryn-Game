//! Native Annihilator stations and the Global forced exit of the admitted run.
use super::*;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::annihilator::{StationAdmission, lever_spent, owns};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn observe_annihilator_stations(
        &self,
        callback: &Callback,
        initiator: (ExactActorRef, GameSessionId),
    ) -> Result<StationAdmission, UseDisposition> {
        self.quests()
            .observe_annihilator_stations(callback, initiator)
            .await
    }

    pub(super) fn transfer_annihilator_group(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        run: &super::timed_encounter::TimedEncounter,
        now: u64,
    ) -> bool {
        self.quests()
            .transfer_annihilator_group(runtime, states, map, run, now)
    }
}
