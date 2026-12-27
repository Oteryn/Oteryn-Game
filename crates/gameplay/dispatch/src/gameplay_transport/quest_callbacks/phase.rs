//! Advisory phase selection; the existing fenced writer rechecks every storage guard.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn select_step_phase(
        &self,
        selected: &mut Vec<(&Callback, u64)>,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        cause: &QuestCause,
    ) {
        self.quests()
            .select_step_phase(selected, actor, session, entered, cause);
    }
}
