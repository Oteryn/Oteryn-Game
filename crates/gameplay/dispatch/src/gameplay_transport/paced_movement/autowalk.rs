//! The walks to an action target of `oteryn-gameplay-dispatch-movement`.
use super::*;

pub use oteryn_gameplay_dispatch_movement::gameplay_transport::paced_movement::autowalk::{
    AutoWalkRoute, AutoWalkTarget,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn item_walk_route(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        target: AutoWalkTarget,
    ) -> Result<Option<AutoWalkRoute>, ()> {
        self.movement()
            .item_walk_route(actor, session, target)
            .await
    }

    pub(in crate::gameplay_transport) async fn item_walk_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected: MovementPositionSnapshot,
        direction: StepDirection,
        follow: Option<(ExactActorRef, MovementPositionSnapshot)>,
    ) -> (
        StepOutcome,
        Option<Duration>,
        Option<MovementPositionSnapshot>,
    ) {
        self.movement()
            .item_walk_step(actor, session, expected, direction, follow)
            .await
    }
}
