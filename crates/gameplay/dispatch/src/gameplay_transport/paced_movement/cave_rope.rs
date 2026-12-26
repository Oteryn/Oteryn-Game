//! The rope step out of the cave is in `oteryn-gameplay-dispatch-movement`.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn man_in_the_cave_step(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        step: MovementPositionSnapshot,
        states: &ChannelSpellStates,
        now: u64,
    ) -> Option<MovementPositionSnapshot> {
        self.movement()
            .man_in_the_cave_step(runtime, actor, session, step, states, now)
    }
}
