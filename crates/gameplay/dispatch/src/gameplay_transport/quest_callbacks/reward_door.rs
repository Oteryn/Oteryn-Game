//! A reward door reads the actual once-claim and commits through the native door book.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn execute_reward_door(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        key: u64,
        expected_revision: u64,
        optional_pvp: Option<bool>,
    ) -> UseDisposition {
        self.quests().execute_reward_door(
            runtime,
            states,
            actor,
            session,
            map,
            key,
            expected_revision,
            optional_pvp,
        )
    }
}
