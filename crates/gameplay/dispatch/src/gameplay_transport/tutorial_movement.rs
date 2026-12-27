//! The tutorial steps of `oteryn-gameplay-dispatch-movement`, and the kit that one of them grants.
use super::ComposedFreshAdmission;
use super::connection::StepOutcome;
use super::paced_movement::MovementWitness;
use super::world_spatial::StepDirection;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{ExactActorRef, GameSessionId};
use std::time::Duration;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn tutorial_paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        self.movement()
            .tutorial_paced_step(actor, session, direction)
            .await
    }

    #[cfg(test)]
    pub(super) async fn tutorial_paced_step_from(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        expected: Option<crate::foundation::MovementPositionSnapshot>,
        witness: Option<MovementWitness>,
    ) -> (StepOutcome, Option<Duration>) {
        self.movement()
            .tutorial_paced_step_from(actor, session, direction, expected, witness)
            .await
    }

    pub(super) async fn grant_tutorial_kit(
        &self,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) {
        // Ordinary movement released its lane. The kit helper takes that same lane
        // for its equipment mutation; admission retries a temporarily refused grant.
        // A step writes worn items only here, so the command's own drop does not cover it.
        let _ = self.save_before_stored_items(&fence.item_fence()).await;
        if !self.states.owes_worn(session) {
            let _writing = self.states.server_item_write(
                session,
                super::owner_copy::Part::Worn,
                super::channel_journal::Unsaved::Overtake,
            );
            let _ = self.grant_newhaven_starter(fence.item_fence()).await;
        }
        // Nothing else ends it: a step is no command on stored items.
        self.end_stored_command(session);
    }
}
