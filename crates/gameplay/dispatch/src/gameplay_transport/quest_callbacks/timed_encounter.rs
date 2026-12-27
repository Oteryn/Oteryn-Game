//! Bounded source timers share the Channel source-owner loop and native carrier.
use super::*;

pub(super) mod shared_trial;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::TimedEncounter;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn prepare_encounter_offering(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        session: GameSessionId,
    ) -> UseDisposition {
        self.quests()
            .prepare_encounter_offering(runtime, map, callback, key, revision, session)
    }

    pub(super) fn publish_encounter_offering(
        &self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        key: u64,
        revision: u64,
        wake: &tokio::sync::Notify,
    ) {
        self.quests()
            .publish_encounter_offering(runtime, map, key, revision, wake);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_shared_ritual(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        cause: QuestCause,
    ) -> Result<TimedEncounter, UseDisposition> {
        self.quests()
            .prepare_shared_ritual(runtime, actor, map, callback, key, revision, cause)
    }

    pub(super) fn publish_shared_ritual(&self, states: &ChannelSpellStates, memo: TimedEncounter) {
        self.quests().publish_shared_ritual(states, memo);
    }

    pub(super) fn prepare_transient_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        source: Position,
    ) -> Result<(MovementLocalPosition, i64), UseDisposition> {
        self.quests()
            .prepare_transient_spawn(runtime, map, callback, source)
    }

    pub(super) fn publish_transient_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        map: &BundleMap,
        callback: &Callback,
        prepared: (MovementLocalPosition, i64),
    ) {
        self.quests()
            .publish_transient_spawn(runtime, states, map, callback, prepared);
    }

    pub(in crate::gameplay_transport) async fn drain_quest_encounter_deadlines(&self) {
        self.quests().drain_quest_encounter_deadlines().await;
    }
}
