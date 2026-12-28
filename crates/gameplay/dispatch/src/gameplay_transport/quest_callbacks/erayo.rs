//! Crystal 201189f data-global/scripts/quests/assassin_outfit/movements_erayo_house.lua.
use super::*;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::erayo::{is_hut_approach, stairs};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn erayo_ring(
        &self,
        session: GameSessionId,
    ) -> Result<bool, ()> {
        self.quests().erayo_ring(session).await
    }

    pub(in crate::gameplay_transport) fn eject_erayo_visitor(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        map: &BundleMap,
        blocker: &dyn crate::map::floor::CellBlocker,
    ) -> Result<MovementPositionSnapshot, crate::movement::MovementError> {
        self.quests()
            .eject_erayo_visitor(runtime, actor, session, origin, map, blocker)
    }
}
