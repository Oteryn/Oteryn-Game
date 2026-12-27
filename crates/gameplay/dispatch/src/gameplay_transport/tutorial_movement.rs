//! Islet-hole refusal and committed movement tutorial transitions.
use super::paced_movement::MovementWitness;
use super::*;
use oteryn_gameplay_quests::tutorial::{FORCEFIELD_ARRIVAL, HOLE_TEXT, ISLET_HOLE, TutorialEvent};
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/npcs/tutorial-hunting.json"),
    hunting: [(i32,i32,i16); 2],
);

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn tutorial_paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        self.tutorial_paced_step_from(actor, session, direction, None, None)
            .await
    }

    pub(super) async fn tutorial_paced_step_from(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        expected: Option<crate::foundation::MovementPositionSnapshot>,
        witness: Option<MovementWitness>,
    ) -> (StepOutcome, Option<Duration>) {
        if self.states.newhaven_travel.held(session) {
            operator_event("event=step_rejected_newhaven_travel");
            return (StepOutcome::rejected(), None);
        }
        if !self.tutorial_enabled().await {
            return self
                .ordinary_paced_step(actor, session, direction, expected, witness)
                .await;
        }
        if !self
            .states
            .tutorial_sessions
            .vocation(session)
            .is_ok_and(|pending| pending.is_none())
        {
            operator_event("event=step_rejected_tutorial_vocation");
            return (StepOutcome::rejected(), None);
        }
        let here = {
            let mut runtime = self.runtime.lock().await;
            if runtime.player_control_facts(actor, session).is_err()
                || runtime.owner_fence().is_err()
                || expected.is_some_and(|expected| {
                    runtime.borrow_movement_position().read(actor) != Ok(expected)
                })
            {
                operator_event("event=step_rejected_stale_position");
                return (StepOutcome::rejected(), None);
            }
            runtime
                .read_actor_position(actor)
                .ok()
                .map(|at| at.position())
        };
        let Some(here) = here else {
            operator_event("event=step_rejected_stale_position");
            return (StepOutcome::rejected(), None);
        };
        let (dx, dy) = direction.delta();
        let into_hole = (here.x + dx, here.y + dy, here.floor) == ISLET_HOLE
            && super::tutorial_session::tutorial_cell(here);
        // Without a transition to settle, the step below proves the session itself.
        if into_hole
            || self
                .states
                .tutorial_sessions
                .step_owes_progress(session, here)
        {
            let fence = match self.current_quest_fence_durable(session).await {
                Ok(Some(fence)) => fence,
                Ok(None) => {
                    operator_event("event=step_rejected_tutorial_fence");
                    return (StepOutcome::rejected(), None);
                }
                Err(error) => {
                    if let Some(busy) = checkout_outcome(&error) {
                        return park_step(busy);
                    }
                    operator_event("event=step_rejected_tutorial_fence");
                    return (StepOutcome::rejected(), None);
                }
            };
            match self.reconcile_tutorial_position_durable(fence, here).await {
                Ok(()) => {}
                Err(LaneStepError::Busy(busy)) => return park_step(busy),
                Err(LaneStepError::Unavailable) => {
                    operator_event("event=step_rejected_tutorial_progress");
                    return (StepOutcome::rejected(), None);
                }
            }
        }
        if into_hole {
            self.states
                .tutorial_sessions
                .notice(session, TutorialNotice::StatusText(HOLE_TEXT.into()));
            return (
                StepOutcome {
                    disposition: StepDisposition::Blocked,
                    moved_to: None,
                },
                None,
            );
        }
        let outcome = self
            .ordinary_paced_step(actor, session, direction, expected, witness)
            .await;
        if let Some(moved) = outcome.0.moved_to {
            let cell = moved.actor_position;
            let event = match (cell.x, cell.y, cell.floor) {
                FORCEFIELD_ARRIVAL => Some(TutorialEvent::Forcefield),
                at if PROFILE.hunting.contains(&at) => Some(TutorialEvent::Hunting),
                _ => None,
            };
            if let Some(event) = event
                && let Ok(Some(fence)) = self.current_quest_fence(session).await
            {
                if self.tutorial_event(fence, event).await.is_err() {
                    operator_event("tutorial_movement_progress_unavailable");
                }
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
        outcome
    }
}
