//! Rafzan's winches commit scenery and the complete departure census together.
use super::*;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::goblin_elevator::{owns};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_goblin_elevator(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        optional_pvp: Option<bool>,
    ) -> UseDisposition {
        self.quests().execute_goblin_elevator(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            optional_pvp,
        )
    }
}
