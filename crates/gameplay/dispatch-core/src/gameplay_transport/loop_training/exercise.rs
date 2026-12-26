//! Core part of `gameplay_transport::loop_training::exercise`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::exercise_training::ExerciseCheckpoint;
use crate::durability::exercise_training::ExerciseCommitted;
use crate::durability::exercise_training::ExerciseDummyKey;
use crate::durability::exercise_training::TrainingWeapon;
use crate::durability::item_timed_state::TimedDefinitionFacts;

pub struct Run {
    pub trace: Option<[u8; 16]>,
    pub start_command_id: u64,
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub weapon: [u8; 16],
    pub definition: TimedDefinitionFacts,
    pub family: usize,
    pub base_gain: u64,
    pub earned_rate: u32,
    pub rate_at_unix_seconds: i64,
    pub rate_boundary: bool,
    pub dummy: ItemKey,
    pub house_dummy: Option<ExerciseDummyKey>,
    pub durable: TrainingWeapon,
    pub spent: u32,
    pub next_tick: u64,
    pub checkpoint_due: u64,
    pub pending: Option<Checkpoint>,
}

/// One retained occurrence: a known receipt replaces its write request, so a
/// later readback never replays the checkpoint or accrues the same ticks again.
pub enum Checkpoint {
    Pending(CurrentCharacterGameplayFence, ExerciseCheckpoint),
    Committed {
        result: ExerciseCommitted,
        checkpoint_due: u64,
    },
}

impl Run {
    pub fn matches_session(&self, admitted: AdmittedSession) -> Option<bool> {
        (admitted.runtime_actor == Some(self.actor) && admitted.item_fence == Some(self.fence))
            .then_some(true)
    }

    pub fn remaining_charges(&self) -> u32 {
        match self.pending.as_ref() {
            Some(Checkpoint::Committed { result, .. }) => result.weapon.charges,
            _ => remaining_charges(self.durable.charges, self.spent),
        }
    }

    pub fn latest_weapon(&self) -> &TrainingWeapon {
        match self.pending.as_ref() {
            Some(Checkpoint::Committed { result, .. }) => &result.weapon,
            _ => &self.durable,
        }
    }
}

pub fn remaining_charges(durable: u32, pending: u32) -> u32 {
    durable.saturating_sub(pending)
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn has_exercise_run(&self, session: GameSessionId, actor: ExactActorRef) -> bool {
        let Some(exercise) = self.states.training.exercise_session(session).await else {
            return false;
        };
        exercise
            .lock()
            .await
            .run
            .as_ref()
            .is_some_and(|run| run.actor == actor)
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn release_house_dummy(&self, run: &Run) {
        let Some(key) = run.house_dummy else { return };
        let budget = crate::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
        let Ok(Some(fence)) = budget
            .retry_durability("exercise_dummy_release", || {
                self.training_fence_durable(run.fence)
            })
            .await
        else {
            return;
        };
        let _ = budget
            .retry_durability("exercise_dummy_release", || {
                self.root
                    .release_exercise_dummy(self.character, self.holder, fence, key)
            })
            .await;
    }
}
