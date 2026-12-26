//! The personal effects of a step are in `oteryn-gameplay-dispatch-movement`.
use super::{ComposedFreshAdmission, ExactActorRef, GameSessionId, MovementPositionSnapshot};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn apply_personal_step_in_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        movement: MovementPositionSnapshot,
    ) -> Option<()> {
        self.movement()
            .apply_personal_step_in_effects(actor, session, movement)
            .await
    }
}
