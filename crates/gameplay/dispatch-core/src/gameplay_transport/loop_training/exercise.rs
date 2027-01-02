//! Core part of `gameplay_transport::loop_training::exercise`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::domain::CharacterRevision;
use crate::durability::exercise_training::ExerciseCheckpoint;
use crate::durability::exercise_training::ExerciseCommitted;
use crate::durability::exercise_training::ExerciseDummyKey;
use crate::durability::exercise_training::TrainingWeapon;
use crate::durability::item_timed_state::TimedDefinitionFacts;
use crate::gameplay_transport::flag_checkout;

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
    /// The Character revision of the last checkpoint installed in this run.
    pub saved_revision: Option<CharacterRevision>,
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

    /// The Character revision that belongs to [`Self::latest_weapon`], once one was saved.
    pub fn latest_revision(&self) -> Option<CharacterRevision> {
        match self.pending.as_ref() {
            Some(Checkpoint::Committed { result, .. }) => Some(result.revision),
            _ => self.saved_revision,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advance {
    Running,
    Stopped,
    StopDeferred,
}

impl Advance {
    pub fn from_running(running: bool) -> Self {
        if running {
            Self::Running
        } else {
            Self::Stopped
        }
    }

    pub fn after_commit_failure(
        error: &crate::durability::DurabilityError,
        stop: bool,
    ) -> Option<Self> {
        defer_exercise_commit(error).then_some(Self::deferred(stop))
    }

    /// The run is unchanged and its next pass repeats the work.
    pub fn deferred(stop: bool) -> Self {
        if stop {
            Self::StopDeferred
        } else {
            Self::Running
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub struct ExerciseCommitBarrier {
    pub reached: tokio::sync::Notify,
    pub resume: tokio::sync::Notify,
    pub release_before_reply: bool,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static EXERCISE_COMMIT_BARRIER:
        (std::cell::Cell<u32>, Arc<ExerciseCommitBarrier>);
    pub static EXERCISE_READBACK_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static EXERCISE_SESSION_READ_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl AdmissionOwners<'_, '_, '_> {
    /// Complete only the retained receipt. Failed reads keep it in the same
    /// session owner; there is no retry wait or checkpoint write in this path.
    pub async fn finish_exercise_checkpoint(
        &self,
        run: &mut Run,
        stop: bool,
        qualified: bool,
    ) -> Option<Advance> {
        let Checkpoint::Committed {
            result,
            checkpoint_due,
        } = run.pending.as_ref()?
        else {
            return None;
        };
        let Some(current) = self.training_fence_durable(run.fence).await.ok()? else {
            return Some(Advance::Stopped);
        };
        if current.expected_character_revision != result.revision {
            // A receipt can outlive an unrelated Character write. It may still
            // install only if its build is current under an unchanged fence.
            let build = self
                .root
                .read_character_build_state(self.character, run.fence.character_id)
                .await
                .ok()?;
            if build != result.build {
                return Some(Advance::Stopped);
            }
            if self.training_fence_durable(run.fence).await.ok()? != Some(current) {
                return None;
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = EXERCISE_SESSION_READ_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        // The revision and build reads are historical evidence. Read the
        // current session before renewing the reservation or publishing.
        let fresh = FreshAdmissionStore::from_root(self.root.clone())
            .try_current_session(run.fence.game_session_id)
            .await
            .ok()?;
        if fresh.session_state() == crate::foundation::GameSessionState::Terminal
            || super::super::item_fence_of(fresh) != Some(run.fence)
        {
            return Some(Advance::Stopped);
        }
        if let Some(key) = run.house_dummy
            && !self
                .root
                .reserve_exercise_dummy(self.character, self.holder, current, key)
                .await
                .ok()?
        {
            return Some(Advance::Stopped);
        }

        // The training owner, spell lane and Character revision slot still
        // serialize this receipt. Requalify the live actor after durable I/O.
        let (runtime, mut states, _) = self.lock_spell_cast_owners(false).await;
        let session = run.fence.game_session_id;
        if runtime.owner_fence().is_err()
            || runtime.player_control_facts(run.actor, session).is_err()
            || runtime.binding().runtime_scope() != run.fence.runtime_scope
            || runtime.binding().scope_generation() != run.fence.scope_ownership_generation
            || !states.current_cooldown_transport(
                run.actor,
                session,
                run.fence.connection_generation.get(),
            )
        {
            return Some(Advance::Stopped);
        }
        let state = states.get_mut(&runtime, run.actor, session)?;
        state.rebase_after_death(&result.build);
        run.durable = result.weapon.clone();
        run.saved_revision = Some(result.revision);
        run.spent = 0;
        run.checkpoint_due = *checkpoint_due;
        run.pending = None;
        Some(Advance::from_running(
            !stop && qualified && run.durable.charges > 0,
        ))
    }
}

/// Parks the command after a read that a busy or slow holder ended. Such a read says
/// nothing about the training, so the command is repeated instead of refused.
pub fn flag_exercise_read(error: crate::durability::DurabilityError) {
    flag_checkout(if defer_exercise_commit(&error) {
        crate::durability::DurabilityError::RootNotReady
    } else {
        error
    });
}

pub fn defer_exercise_commit(error: &crate::durability::DurabilityError) -> bool {
    error.is_holder_unavailable()
        || matches!(
            error,
            crate::durability::DurabilityError::RootPassDeadlineExceeded
                | crate::durability::DurabilityError::Database(
                    crate::durability::SqlxFailureClass::RetryableStatement
                )
        )
}
