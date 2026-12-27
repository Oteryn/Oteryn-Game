//! The paced step of `oteryn-gameplay-dispatch-movement` and the publications it owes.
use super::*;
use crate::foundation::MovementPositionSnapshot;

mod autowalk;
#[cfg(test)]
pub(super) mod drunk;
pub(super) mod special_movement;
pub(super) mod underwater_drown;
pub use autowalk::{AutoWalkRoute, AutoWalkTarget};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::{
    MovementWitness, PendingStepPublication, PlayerDoorAccess, StepDrainError, movement_failure,
    unmoved_step_at_deadline,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::{StepCallback, player_bundle_doors};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::player_trade::STEP_TRADE_CHECKOUT_BARRIER;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::paced_movement::{
    FIELD_STEP_DOOR_WAIT, STEP_CALLBACK_BARRIER, STEP_PREFLIGHT_BARRIER,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::spite_step::STEP_SPITE_RESOLUTION_FAULT;
pub(super) use oteryn_gameplay_dispatch_movement::gameplay_transport::paced_movement::{PendingStepReward, StepPublication, monster_trap, tile_mechanics};
pub(super) use special_movement::door_step_out_destination;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn ordinary_paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        expected: Option<MovementPositionSnapshot>,
        witness: Option<MovementWitness>,
    ) -> (StepOutcome, Option<Duration>) {
        // A node parses this content while it boots. A test process has no boot, and its first
        // step would parse it while the step holds the database connection.
        let _ = super::load_step_content();
        self.movement()
            .ordinary_paced_step(actor, session, direction, expected, witness)
            .await
    }

    pub(super) async fn settle_step_publications(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.movement()
            .settle_step_publications(actor, session)
            .await
    }

    pub(super) async fn defer_departed_door(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        doorway: special_movement::DepartedDoorway,
        committed: MovementPositionSnapshot,
    ) {
        self.movement()
            .defer_departed_door(actor, session, doorway, committed)
            .await
    }

    pub(super) async fn drain_step_publication(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<MovementPositionSnapshot>, StepDrainError> {
        self.movement().drain_step_publication(actor, session).await
    }
}
