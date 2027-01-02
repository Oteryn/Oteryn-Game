//! Tutorial composition. Reads are retried from the durable owner rather than dropping
//! a session's tracking after a failed read. No Channel lock is held during PostgreSQL work.
use super::{ComposedFreshAdmission, LaneStepError};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{GameSessionId, MovementLocalPosition};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_quests::tutorial::{TutorialProgress, TutorialStep};

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::tutorial_session::TutorialSessions;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::tutorial_session::owed;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::tutorial_session::tutorial_cell;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::tutorial_session::NO_PROGRESS;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn complete_tutorial_islet_admission(
        &self,
        budget: &super::AdmissionRetryBudget<'_>,
        actor: crate::foundation::ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        if !self.tutorial_enabled().await {
            return true;
        }
        let fence = match self.current_quest_fence_within(budget, session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return super::refuse_arrival("tutorial_fence", "session_ended"),
            Err(()) => return super::refuse_arrival("tutorial_fence", "unavailable"),
        };
        let stored = match budget
            .retry_unavailable(async || {
                self.tutorial_progress(fence)
                    .await
                    .map_err(|()| super::AdmissionRefusal::Unavailable)
            })
            .await
        {
            Ok(Some(stored)) => stored,
            Ok(None) => return true,
            Err(_) => return super::refuse_arrival("tutorial_progress", "unavailable"),
        };
        if !stored.pending_islet {
            return true;
        }
        let placed = {
            let runtime = self.runtime.lock().await;
            if runtime.player_control_facts(actor, session).is_err()
                || runtime.owner_fence().is_err()
            {
                return super::refuse_arrival("tutorial_actor", "not_current");
            }
            let Ok(position) = runtime.read_actor_position(actor) else {
                return super::refuse_arrival("tutorial_actor", "unpositioned");
            };
            self.placed_record(&runtime, position.position())
        };
        match budget
            .retry_refused_pass(super::progression_pass_refused, async || {
                self.root
                    .complete_tutorial_islet_placement(self.character, self.holder, fence, placed)
                    .await
            })
            .await
        {
            Ok(true) => {
                self.track_respawned(session, actor, &placed, fence);
                true
            }
            Ok(false) => true,
            Err(error) => super::refuse_arrival("tutorial_placement", format_args!("{error:?}")),
        }
    }

    pub(super) async fn tutorial_enabled(&self) -> bool {
        self.owners.tutorial_enabled().await
    }

    pub(super) async fn read_tutorial_admission_position(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<super::last_position::AdmissionPosition, ()> {
        self.owners.read_tutorial_admission_position(fence).await
    }

    pub(super) async fn reconcile_tutorial_position_durable(
        &self,
        fence: CurrentCharacterGameplayFence,
        cell: MovementLocalPosition,
    ) -> Result<(), LaneStepError> {
        self.owners
            .reconcile_tutorial_position_durable(fence, cell)
            .await
    }
}

#[cfg(test)]
#[test]
fn settled_or_missing_progress_owes_a_step_nothing_until_it_is_written() -> Result<(), String> {
    let mut id = [7; 16];
    (id[6], id[8]) = (0x70, 0x80);
    let session = GameSessionId::decode(&id).map_err(|error| format!("{error:?}"))?;
    let at = |x, y| MovementLocalPosition { x, y, floor: 7 };
    let (islet, land, hunting) = (at(32534, 32513), at(32544, 32515), at(32561, 32485));
    let sessions = TutorialSessions::default();
    // Nothing is known yet: only the land behind the forcefield asks.
    assert!(!sessions.step_owes_progress(session, islet));
    assert!(sessions.step_owes_progress(session, land));

    sessions.retain_progress(session, 0, NO_PROGRESS);
    assert!(!sessions.step_owes_progress(session, land));
    assert!(!sessions.step_owes_progress(session, hunting));

    // The write drops the known value, and a read that started before it is not kept.
    sessions.progress_changed(session);
    assert!(sessions.step_owes_progress(session, land));
    sessions.retain_progress(session, 0, NO_PROGRESS);
    assert!(sessions.step_owes_progress(session, land));

    let mut progress = TutorialProgress {
        step: TutorialStep::Island,
        hunting: true,
        corruptor: true,
    };
    sessions.retain_progress(session, 1, progress);
    assert!(!sessions.step_owes_progress(session, land));
    assert!(sessions.step_owes_progress(session, hunting));
    progress.step = TutorialStep::Islet;
    progress.hunting = false;
    sessions.retain_progress(session, 1, progress);
    assert!(sessions.step_owes_progress(session, land));
    assert_eq!(owed(progress, hunting), (true, true));
    Ok(())
}
