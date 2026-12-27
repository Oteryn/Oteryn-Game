//! Actual actor-end/checkpoint D151 save. Unknown outcomes retain the original
//! occurrence in the player's existing state and reconcile before new attempts.
use super::super::{ComposedFreshAdmission, SecureIdentifiers};
use crate::durability::DurabilityError;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::character_build::{BuildCommitOutcome, BuildFormula, BuildOccurrence};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState};
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::spell::mana_training::RetainedTrainingCheckpoint;
#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static TRAINING_READBACK_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum TrainingSave {
    NotApplicable,
    Saved,
    FencedOut,
    Unknown,
}
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn lock_training_turn(
        &self,
        character: crate::domain::CharacterId,
    ) -> Result<
        (
            RevisionSlot,
            tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
            tokio::sync::MutexGuard<'_, super::ChannelSpellStates>,
        ),
        DurabilityError,
    > {
        let deadline = crate::gameplay_transport::operation_deadline(
            crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        );
        crate::gameplay_transport::within_operation(deadline, async {
            loop {
                let slot = self
                    .root
                    .without_holder_reservation(self.revision_sequencer.acquire(character))
                    .await;
                let Ok(runtime) = self.runtime.try_lock() else {
                    drop(slot);
                    drop(
                        self.root
                            .without_holder_reservation(self.runtime.lock())
                            .await,
                    );
                    continue;
                };
                let Ok(states) = self.states.spell_states.try_lock() else {
                    drop((runtime, slot));
                    drop(
                        self.root
                            .without_holder_reservation(self.states.spell_states.lock())
                            .await,
                    );
                    continue;
                };
                return (slot, runtime, states);
            }
        })
        .await
        .map_err(|_| DurabilityError::RootPassDeadlineExceeded)
    }

    pub(in crate::gameplay_transport) async fn save_spell_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> TrainingSave {
        self.save_spell_training_checked(actor, session, force)
            .await
            .unwrap_or(TrainingSave::Unknown)
    }

    /// Keep an exhausted checkout at the training fence distinct from unknown writes.
    pub(in crate::gameplay_transport) async fn save_spell_training_checked(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> Result<TrainingSave, DurabilityError> {
        let budget = AdmissionRetryBudget::for_command(self.root);
        self.save_spell_training_checked_with_budget(actor, session, force, &budget)
            .await
    }

    pub(in crate::gameplay_transport) async fn run_training_checkpoints(
        &self,
        shutdown: &oteryn_foundation::CancellationToken,
    ) {
        let Some(formula) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula())
        else {
            return;
        };
        let mut cadence = tokio::time::interval(std::time::Duration::from_secs(1));
        cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => return,
                _ = cadence.tick() => {}
                () = self.states.training_checkpoint_due.notified() => {}
            }
            Box::pin(self.run_deferred_prey_load()).await;
            let now = self.owner_now().get();
            let due: Vec<_> = self
                .states
                .spell_states
                .lock()
                .await
                .actors
                .iter()
                .filter(|(_, _, state)| state.training_checkpoint_due_at(formula, now, false))
                .map(|(actor, session, _)| (*actor, *session))
                .collect();
            for (actor, session) in due {
                if shutdown.is_cancelled() {
                    return;
                }
                let _ = self.run_training_checkpoint_attempt(actor, session).await;
            }
        }
    }

    pub(in crate::gameplay_transport) async fn run_training_checkpoint_attempt(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> TrainingSave {
        self.root
            .with_background_operation(async {
                let budget = AdmissionRetryBudget::for_optional_read(self.root);
                crate::gameplay_transport::within_operation(
                    budget.deadline,
                    self.save_training_checkpoint(actor, session, false, &budget),
                )
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or(TrainingSave::Unknown)
            })
            .await
    }

    /// Lets a step wait for the pending commit `kind` of its actor. `Ok`: look again. `Err`: the
    /// time of the attempt is over and the step parks.
    pub(in crate::gameplay_transport) async fn await_pending_commit(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        kind: &str,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), crate::gameplay_transport::HolderBusy> {
        let settled = if kind == crate::gameplay_transport::actor_spell::PENDING_TRAINING {
            self.settle_pending_training(actor, session, budget).await
        } else {
            budget.retries_observation().await
        };
        if settled {
            return Ok(());
        }
        crate::gameplay_transport::operator_event(&format!(
            "event=step_parked_pending_spell kind={kind}"
        ));
        Err(crate::gameplay_transport::HolderBusy::deadline())
    }

    /// Finishes the checkpoint a background save left pending, for a command that must not run
    /// before it. The retained occurrence makes a repeated save safe, and the Character's
    /// revision slot orders it with the background save. `false`: it is still pending.
    async fn settle_pending_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> bool {
        loop {
            match self
                .save_training_checkpoint(actor, session, false, budget)
                .await
            {
                Ok(TrainingSave::Saved | TrainingSave::NotApplicable) => return true,
                Ok(TrainingSave::FencedOut) => return false,
                Ok(TrainingSave::Unknown) | Err(_) => {}
            }
            if !budget
                .retries_unavailable(crate::gameplay_transport::AdmissionRefusal::Unavailable)
                .await
            {
                return false;
            }
        }
    }

    pub(in crate::gameplay_transport) async fn save_periodic_spell_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> TrainingSave {
        if !self.root.background_holder_ready() {
            return TrainingSave::NotApplicable;
        }
        let budget = AdmissionRetryBudget::for_optional_read(self.root);
        // The next round of the list takes the stamina with the tries that wait for it.
        let listed = self
            .next_round_trains(actor, session)
            .await
            .then_some(TrainingSave::NotApplicable);
        self.save_training_support(actor, session, false, listed, &budget)
            .await
            .map_or_else(|outcome| outcome, |()| TrainingSave::NotApplicable)
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn save_spell_training_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> TrainingSave {
        self.save_spell_training_checked_with_budget(actor, session, force, budget)
            .await
            .unwrap_or(TrainingSave::Unknown)
    }

    pub(in crate::gameplay_transport) async fn save_spell_training_checked_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<TrainingSave, DurabilityError> {
        crate::gameplay_transport::within_operation(
            budget.deadline,
            self.save_spell_training_until(actor, session, force, budget),
        )
        .await
        .unwrap_or(Ok(TrainingSave::Unknown))
    }

    async fn save_spell_training_until(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<TrainingSave, DurabilityError> {
        let listed = self.list_training(actor, session, force, budget).await;
        if force && listed == Some(TrainingSave::Unknown) {
            return Ok(TrainingSave::Unknown);
        }
        if let Err(outcome) = self
            .save_training_support(actor, session, force, listed, budget)
            .await
        {
            return Ok(outcome);
        }
        let last = self
            .save_training_checkpoint(actor, session, force, budget)
            .await?;
        Ok(match last {
            TrainingSave::NotApplicable => listed.unwrap_or(last),
            last => last,
        })
    }

    async fn save_training_support(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        listed: Option<TrainingSave>,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), TrainingSave> {
        match self
            .save_weapon_proficiency_with_budget(actor, session, force, budget)
            .await
        {
            TrainingSave::Unknown => return Err(TrainingSave::Unknown),
            TrainingSave::FencedOut => return Err(TrainingSave::FencedOut),
            TrainingSave::NotApplicable | TrainingSave::Saved => {}
        }
        // Resting gains use their own retained occurrence and must be acknowledged before
        // hunting debits. If activity continued after an unknown gain outcome, the debit is
        // then committed from the acknowledged gained value rather than entering the gain path.
        for _ in 0..2 {
            match self
                .save_resting_stamina_with_budget(actor, session, budget)
                .await
            {
                TrainingSave::Unknown => return Err(TrainingSave::Unknown),
                TrainingSave::FencedOut => return Err(TrainingSave::FencedOut),
                TrainingSave::NotApplicable => break,
                TrainingSave::Saved => {}
            }
        }
        // A retained receipt may leave spending accumulated after its unknown outcome.
        // Drain that successor before an actor-end save can report success. What the list of the
        // Channel took is spent there.
        let turns = if force || listed.is_none() { 2 } else { 0 };
        for _ in 0..turns {
            match self
                .save_hunting_stamina_with_budget(actor, session, budget)
                .await
            {
                TrainingSave::Unknown => return Err(TrainingSave::Unknown),
                TrainingSave::FencedOut => return Err(TrainingSave::FencedOut),
                TrainingSave::NotApplicable => break,
                TrainingSave::Saved => {}
            }
        }
        if force
            && self
                .states
                .spell_states
                .lock()
                .await
                .stamina_to_flush(actor, session)
        {
            return Err(TrainingSave::Unknown);
        }
        if !self.training_before_save(actor, session, force).await {
            return Err(TrainingSave::Unknown);
        }
        Ok(())
    }

    async fn save_training_checkpoint(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<TrainingSave, DurabilityError> {
        if let Some(listed) = self.list_training(actor, session, force, budget).await {
            return Ok(listed);
        }
        let saved = self
            .save_spell_training_once(actor, session, force, budget)
            .await?;
        if saved != TrainingSave::Saved
            || !self
                .spell_training_successor_due(actor, session, force)
                .await
        {
            return Ok(saved);
        }
        // A replayed receipt merged the hits resolved while it was retained. A level they
        // reach is written now, never left to the cadence (SKILLS-0 §3.4); a forced save
        // writes all of them.
        Ok(
            match self
                .save_spell_training_once(actor, session, force, budget)
                .await?
            {
                TrainingSave::NotApplicable => TrainingSave::Saved,
                other => other,
            },
        )
    }
    async fn spell_training_successor_due(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> bool {
        let Some(formula) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula())
        else {
            return false;
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        states
            .get_mut(&runtime, actor, session)
            .is_some_and(|state| state.training_successor_due(formula, force))
    }
    async fn save_spell_training_once(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<TrainingSave, DurabilityError> {
        let formula = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula());
        let Some(formula) = formula else {
            return Ok(TrainingSave::NotApplicable);
        };
        if !self
            .states
            .spell_states
            .lock()
            .await
            .actors
            .iter()
            .any(|(candidate, owner, state)| {
                *candidate == actor
                    && *owner == session
                    && state.training_checkpoint_due_at(formula, self.owner_now().get(), force)
            })
        {
            return Ok(TrainingSave::NotApplicable);
        }
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let (current, _) = match budget
            .retry_durability("training_session", async || {
                store.current_session_at(session).await
            })
            .await
        {
            Ok(value) => value,
            Err(error) if error.is_holder_unavailable() => return Err(error),
            Err(_) => return Ok(TrainingSave::Unknown),
        };
        if current.session_state() == GameSessionState::Terminal {
            return Ok(TrainingSave::FencedOut);
        }
        let Ok(character) =
            crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
        else {
            return Ok(TrainingSave::Unknown);
        };
        let root = match budget
            .retry_durability("training_character", async || {
                self.root
                    .read_current_character(self.character, character)
                    .await
                    .map_err(character_read_error)
            })
            .await
        {
            Ok(value) => value,
            Err(error) if error.is_holder_unavailable() => return Err(error),
            Err(_) => return Ok(TrainingSave::Unknown),
        };
        let current_fence = CurrentCharacterGameplayFence {
            character_id: character,
            game_session_id: session,
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
            expected_character_revision: root.revision,
        };
        // Keep the existing reservation order. The writer independently verifies
        // the readback's generation and root revision when this slot is acquired.
        let Ok((slot, runtime, mut states)) = self.lock_training_turn(character).await else {
            return Ok(TrainingSave::Unknown);
        };
        let binding = runtime.binding();
        if current_fence.runtime_scope != binding.runtime_scope()
            || current_fence.scope_ownership_generation != binding.scope_generation()
            || runtime.player_control_facts(actor, session).is_err()
            || runtime.owner_fence().is_err()
        {
            return Ok(TrainingSave::FencedOut);
        }
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            return Ok(TrainingSave::NotApplicable);
        };
        let retained = if let Some(retained) = state.pending_training_checkpoint() {
            if retained.formula_digest != formula.digest() {
                return Ok(TrainingSave::Unknown);
            }
            retained.clone()
        } else {
            // The stored build is behind memory while the list has training of this session.
            if self.owes_training(session) {
                return Ok(TrainingSave::Unknown);
            }
            let Some(occurrence) = SecureIdentifiers::random::<16>().and_then(|mut bytes| {
                bytes[6] = (bytes[6] & 15) | 0x70;
                bytes[8] = (bytes[8] & 63) | 0x80;
                BuildOccurrence::from_bytes(bytes).ok()
            }) else {
                return Ok(TrainingSave::Unknown);
            };
            let prepared = match state.prepare_training_checkpoint(
                self.owner_now().get(),
                formula,
                occurrence,
                force,
            ) {
                Ok(Some(prepared)) => prepared,
                Ok(None) => return Ok(TrainingSave::NotApplicable),
                Err(_) => return Ok(TrainingSave::Unknown),
            };
            let retained =
                RetainedTrainingCheckpoint::new(current_fence, prepared, formula.digest());
            if state.retain_training_checkpoint(retained.clone()).is_err() {
                return Ok(TrainingSave::Unknown);
            }
            retained
        };
        // The retained checkpoint reserves the exact live predecessor. SQL
        // independently verifies its durable session and Character fence.
        drop(states);
        drop(runtime);
        let outcome = slot
            .commit_training_checkpoint(
                self.root,
                self.character,
                self.holder,
                retained.fence,
                retained.prepared.request.clone(),
                formula,
            )
            .await;
        // The write consumed the revision slot. Readback revalidates the exact occurrence.
        if matches!(outcome, Err(CharacterProgressionError::RespawnPending)) {
            return Ok(TrainingSave::FencedOut);
        }
        #[cfg(test)]
        if let Ok(barrier) = TRAINING_READBACK_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        Ok(budget
            .retry_durability("training_readback", async || {
                self.finish_training_checkpoint_once(actor, session, &store, &retained, &outcome)
                    .await
            })
            .await
            .unwrap_or(TrainingSave::Unknown))
    }

    /// One readback attempt after a single write. Root acquisition misses leave
    /// before any live mutation, so its caller can wait without these guards.
    async fn finish_training_checkpoint_once(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        store: &FreshAdmissionStore,
        expected: &RetainedTrainingCheckpoint,
        outcome: &Result<BuildCommitOutcome, CharacterProgressionError>,
    ) -> Result<TrainingSave, DurabilityError> {
        let (receipt, refresh) = match outcome {
            Ok(
                BuildCommitOutcome::Committed(receipt)
                | BuildCommitOutcome::AlreadyCommitted(receipt),
            ) => (Some(receipt.clone()), None),
            Err(CharacterProgressionError::RespawnPending) => return Ok(TrainingSave::FencedOut),
            Err(error) => {
                let receipt = self
                    .root
                    .reconcile_character_build(self.character, expected.prepared.request.occurrence)
                    .await
                    .map_err(progression_read_error)?;
                let refresh = if receipt.is_none() {
                    let refence = match error {
                        CharacterProgressionError::CharacterRevisionMismatch => false,
                        CharacterProgressionError::AuthorityRejected => true,
                        _ => return Ok(TrainingSave::Unknown),
                    };
                    let current = self
                        .uncommitted_checkpoint_fence(store, session, expected)
                        .await;
                    let fence = match current {
                        Ok(Some(fence)) => fence,
                        Ok(None) if refence => return Ok(TrainingSave::FencedOut),
                        Ok(None) => return Ok(TrainingSave::Unknown),
                        Err(error) if !refence || error.is_holder_unavailable() => {
                            return Err(error);
                        }
                        Err(_) => return Ok(TrainingSave::FencedOut),
                    };
                    Some((fence, refence))
                } else {
                    None
                };
                (receipt, refresh)
            }
        };
        let fresh = if receipt.is_some() {
            Some(store.current_session_at(session).await?.0)
        } else {
            None
        };
        let (_slot, runtime, mut states) =
            self.lock_training_turn(expected.fence.character_id).await?;
        if runtime.owner_fence().is_err() || runtime.player_control_facts(actor, session).is_err() {
            return Ok(TrainingSave::FencedOut);
        }
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            // A newly reserved spell is not proof of stale authority.
            return Ok(TrainingSave::Unknown);
        };
        let binding = runtime.binding();
        if let Some(fresh) = &fresh
            && (fresh.session_state() == GameSessionState::Terminal
                || fresh.current_connection_generation() != expected.fence.connection_generation
                || fresh.current_character_lease().generation()
                    != expected.fence.character_lease_generation
                || fresh.current_runtime_scope() != expected.fence.runtime_scope
                || fresh.current_scope_generation() != expected.fence.scope_ownership_generation
                || fresh.current_runtime_scope() != binding.runtime_scope()
                || fresh.current_scope_generation() != binding.scope_generation())
        {
            return Ok(TrainingSave::FencedOut);
        }
        if receipt.is_some() && expected.was_installed() {
            return Ok(TrainingSave::Saved);
        }
        let Some(retained) = state.pending_training_checkpoint() else {
            return Ok(TrainingSave::Unknown);
        };
        if retained.fence != expected.fence
            || retained.formula_digest != expected.formula_digest
            || retained.prepared.request != expected.prepared.request
        {
            return Ok(TrainingSave::Unknown);
        }
        // Hits may bank while the readback waits. Keep their current retained
        // copy; the physical request, formula and authority above must not move.
        let retained = retained.clone();
        if let Some((fence, refence)) = refresh {
            if fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
            {
                return Ok(if refence {
                    TrainingSave::FencedOut
                } else {
                    TrainingSave::Unknown
                });
            }
            if refence {
                if state
                    .refence_uncommitted_training_checkpoint(&retained, fence)
                    .is_err()
                {
                    return Ok(TrainingSave::FencedOut);
                }
            } else {
                let _ = state.refresh_training_checkpoint_revision(&retained, fence);
            }
            return Ok(TrainingSave::Unknown);
        }
        let Some(receipt) = receipt else {
            return Ok(TrainingSave::Unknown);
        };
        if state
            .commit_training_checkpoint(retained.prepared, &receipt)
            .is_err()
        {
            return Ok(TrainingSave::Unknown);
        }
        Ok(TrainingSave::Saved)
    }
    /// The current gameplay fence for a retained checkpoint the writer proved uncommitted (a
    /// rollback, or a refusal with no receipt for its occurrence): its build is still the
    /// durable build, the Character revision is bracketed unchanged around that read, and the
    /// session is independently resolved and not terminal. A moved build, revision or
    /// session yields `Ok(None)`; acquisition failures remain typed for the readback owner.
    async fn uncommitted_checkpoint_fence(
        &self,
        store: &FreshAdmissionStore,
        session: GameSessionId,
        retained: &RetainedTrainingCheckpoint,
    ) -> Result<Option<CurrentCharacterGameplayFence>, DurabilityError> {
        let character = retained.fence.character_id;
        let before_root = self
            .root
            .read_current_character(self.character, character)
            .await
            .map_err(character_read_error)?;
        let build = self
            .root
            .read_character_build_state(self.character, character)
            .await
            .map_err(progression_read_error)?;
        let after_root = self
            .root
            .read_current_character(self.character, character)
            .await
            .map_err(character_read_error)?;
        let (fresh, _) = store.current_session_at(session).await?;
        if build != retained.prepared.request.before
            || before_root.revision != after_root.revision
            || fresh.session_state() == GameSessionState::Terminal
        {
            return Ok(None);
        }
        Ok(Some(CurrentCharacterGameplayFence {
            character_id: character,
            game_session_id: session,
            connection_generation: fresh.current_connection_generation(),
            character_lease_generation: fresh.current_character_lease().generation(),
            runtime_scope: fresh.current_runtime_scope(),
            scope_ownership_generation: fresh.current_scope_generation(),
            expected_character_revision: after_root.revision,
        }))
    }
}

fn character_read_error(error: CharacterAuthorityError) -> DurabilityError {
    match error {
        CharacterAuthorityError::Unavailable(error) => error,
        CharacterAuthorityError::Rejected
        | CharacterAuthorityError::Conflict
        | CharacterAuthorityError::NameUnavailable => DurabilityError::CommitRejected,
    }
}

fn progression_read_error(error: CharacterProgressionError) -> DurabilityError {
    match error {
        CharacterProgressionError::Unavailable(error) => error,
        _ => DurabilityError::CommitRejected,
    }
}
