//! Advance the character's supply voyage through the live Channel movement owner.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn make_believe_awaits_arrival(
        &self,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) -> bool {
        self.quests().make_believe_awaits_arrival(session, at)
    }

    pub(in crate::gameplay_transport) async fn drain_make_believe_arrivals(&self) {
        self.quests().drain_make_believe_arrivals().await;
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn start_recifar_gong(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        pattern: i64,
    ) {
        self.quests()
            .start_recifar_gong(runtime, states, actor, session, pattern);
    }

    pub(in crate::gameplay_transport) async fn drain_recifar_gong(&self) {
        self.quests().drain_recifar_gong().await;
    }
}
