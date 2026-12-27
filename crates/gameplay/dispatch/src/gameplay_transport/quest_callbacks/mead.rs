//! Crystal action_mead.lua:1-4,18-21: failed sips briefly display Item111.
use super::*;
use oteryn_gameplay_quests::quest::QuestTrackChange;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn bite_awake_bear(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        actor: ExactActorRef,
        command: CommandRef,
    ) -> UseDisposition {
        self.quests()
            .bite_awake_bear(runtime, states, map, actor, command)
    }

    pub(in crate::gameplay_transport) fn project_mead_blackout(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        command: CommandRef,
        changes: &[QuestTrackChange],
        map: &BundleMap,
    ) -> bool {
        self.quests()
            .project_mead_blackout(runtime, states, actor, command, changes, map)
    }
}
