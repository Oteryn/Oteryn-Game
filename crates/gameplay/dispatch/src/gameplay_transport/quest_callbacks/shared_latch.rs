//! Multi-switch encounters use the same map scene and deadline owners as single switches.
use super::*;
use crate::map::view::EntryFacts;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pull_shared_latch(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        callback: &Callback,
        map: &BundleMap,
        key: u64,
        revision: u64,
        entry: EntryFacts,
    ) -> UseDisposition {
        self.quests()
            .pull_shared_latch(runtime, states, actor, callback, map, key, revision, entry)
    }

    pub(super) fn tick_shared_latch(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        memo: &mut super::timed_encounter::TimedEncounter,
        now: u64,
    ) -> bool {
        self.quests()
            .tick_shared_latch(runtime, states, map, memo, now)
    }
}
