//! Skill tries, paid mana and hunting stamina in the list of the Channel. They are recorded in the
//! moment in which memory counts them as banked, so no cast, hit or step waits for their commit.
//!
//! The writers that commit by themselves (`training_save`, `hunting_stamina`) stay for everything
//! the list cannot carry: a Channel without a list, a House, a running exercise weapon, stamina
//! that grows, and stamina that falls while no try and no mana waits. They write nothing while an
//! entry of the same session is unsaved, because the stored values are behind memory then. For the
//! same reason a cast writes no build of its own once the list has taken the training of its
//! caster: it banks its mana, and a level that it reaches is recorded here.
use super::actor_spell::{ChannelSpellStates, PENDING_TRAINING, TrainingSave};
use super::channel_journal::{ChannelJournal, Ended, NotRecorded};
use super::{AdmissionRetryBudget, ComposedFreshAdmission, SecureIdentifiers};
use crate::domain::CharacterRevision;
use crate::durability::channel_batch::{SaveSession, TrainingChange};
use crate::durability::character_build::{BuildOccurrence, CommittedBuildChange};
use crate::foundation::{ExactActorRef, GameSessionId};
use std::time::Duration;

/// How long to look for a running exercise weapon. Its owner is locked while it writes, and a run
/// that writes is a run.
const RUN_WITHIN: Duration = Duration::from_millis(20);

/// Which training is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Take {
    /// All of it now. It waits for whoever has the Character.
    Forced,
    /// All of it. A Character that is busy is left for the next round.
    Round,
    /// Only what reaches a level now. The rest goes with the next round of the saver, so that the
    /// commands that need the stored rows do not find an unsaved entry between two rounds.
    Due,
}

/// What became of the training of one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listed {
    Recorded,
    Nothing,
    /// The list cannot carry it.
    Direct,
    /// Something else has the Character or the list now.
    Busy,
    /// The play of the session went back or has ended. Nothing of it may be written any more.
    Over,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Save the training of `session` through the list. `None`: write it directly. A forced save
    /// answers when it is durable. Another one records a new level only, and leaves the rest to
    /// the next round of the saver.
    ///
    /// The caller holds no lane, no `RevisionSlot` and no guard of the runtime.
    pub(super) async fn list_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Option<TrainingSave> {
        let (journal, owner) = self.training_list(session)?;
        let take = if force { Take::Forced } else { Take::Due };
        let listed = self.record_training(journal, owner, actor, take).await;
        if force
            && journal.owes_training(session)
            && !journal.items_saved(&[owner], &[], budget.deadline).await
        {
            return Some(TrainingSave::Unknown);
        }
        match listed {
            Listed::Recorded => Some(TrainingSave::Saved),
            Listed::Nothing | Listed::Over => Some(TrainingSave::NotApplicable),
            Listed::Busy if !force => Some(TrainingSave::Unknown),
            // A commit-first action has saved the list before it froze it, and a planned stop
            // too, so the direct writer continues from the stored values.
            Listed::Direct | Listed::Busy => None,
        }
    }

    /// Whether an entry with training of `session` is unsaved. A writer outside the list asks this
    /// under the lock of the spell states, and writes nothing then.
    pub(super) fn owes_training(&self, session: GameSessionId) -> bool {
        self.states
            .journal
            .get()
            .is_some_and(|journal| journal.owes_training(session))
    }

    /// Whether the next round of the saver takes the hunting stamina of `session` along with the
    /// tries and the mana that wait.
    pub(super) async fn next_round_trains(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.training_list(session).is_some()
            && self
                .states
                .spell_states
                .lock()
                .await
                .waits_to_train(actor, session)
    }

    /// The training of every player here, for one round of the saver.
    pub(super) async fn record_everybody_s_training(&self, journal: &ChannelJournal) {
        for (session, actor) in self.states.last_positions.tracked_actors() {
            if let Some((_, owner)) = self.training_list(session) {
                // What is not recorded now is taken in the next round, or by the direct writers.
                let listed = self
                    .record_training(journal, owner, actor, Take::Round)
                    .await;
                if matches!(listed, Listed::Direct | Listed::Busy)
                    && journal.wants_values()
                    && self.training_is_left(actor, session).await
                {
                    journal.values_left_out();
                }
            }
        }
    }

    /// Whether training waits that no run writes by itself.
    async fn training_is_left(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        {
            let states = self.states.spell_states.lock().await;
            if !states.waits_to_train(actor, session) && !states.stamina_to_flush(actor, session) {
                return false;
            }
        }
        let run = tokio::time::timeout(RUN_WITHIN, self.has_exercise_run(session, actor)).await;
        !matches!(run, Ok(true))
    }

    fn training_list(&self, session: GameSessionId) -> Option<(&ChannelJournal, SaveSession)> {
        let journal: &ChannelJournal = self.states.journal.get()?;
        let owner = self
            .states
            .last_positions
            .listed(session)
            .or_else(|| journal.session_of(session))?;
        Some((journal, owner))
    }

    async fn record_training(
        &self,
        journal: &ChannelJournal,
        owner: SaveSession,
        actor: ExactActorRef,
        take: Take,
    ) -> Listed {
        let session = owner.game_session;
        if journal.ending(owner) == Some(Ended::Over) {
            return Listed::Over;
        }
        let Some(formula) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula())
        else {
            return Listed::Direct;
        };
        {
            let now = self.owner_now().get();
            let states = self.states.spell_states.lock().await;
            let wanted = match take {
                Take::Forced | Take::Round => {
                    states.waits_to_train(actor, session) || states.stamina_to_flush(actor, session)
                }
                Take::Due => states.actors.iter().any(|(owned, played, state)| {
                    *owned == actor
                        && *played == session
                        && state.training_checkpoint_due_at(formula, now, false)
                }),
            };
            if !wanted {
                return Listed::Nothing;
            }
        }
        // A run writes the build by itself and goes on from what it wrote.
        let run = tokio::time::timeout(RUN_WITHIN, self.has_exercise_run(session, actor)).await;
        if !matches!(run, Ok(false)) {
            return Listed::Direct;
        }
        let (_slot, runtime, mut states) = if take == Take::Forced {
            match self.lock_training_turn(owner.character).await {
                Ok(turn) => turn,
                Err(_) => return Listed::Busy,
            }
        } else {
            let runtime = self.runtime.lock().await;
            // Whoever has the slot may be writing this build.
            let Some(slot) = self.revision_sequencer.try_acquire(owner.character) else {
                return Listed::Busy;
            };
            (slot, runtime, self.states.spell_states.lock().await)
        };
        if runtime.owner_fence().is_err() || runtime.player_control_facts(actor, session).is_err() {
            return Listed::Direct;
        }
        match states.pending_spell_commit_kind(actor, session) {
            None => {}
            Some(PENDING_TRAINING) => return Listed::Direct,
            Some(_) => return Listed::Busy,
        }
        let Some(stamina) = states.listed_stamina(actor, session) else {
            return Listed::Direct;
        };
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            return Listed::Busy;
        };
        let Some(occurrence) = SecureIdentifiers::random::<16>().and_then(|mut bytes| {
            bytes[6] = (bytes[6] & 15) | 0x70;
            bytes[8] = (bytes[8] & 63) | 0x80;
            BuildOccurrence::from_bytes(bytes).ok()
        }) else {
            return Listed::Busy;
        };
        let now = self.owner_now().get();
        let prepared = match state.prepare_training_checkpoint(now, formula, occurrence, true) {
            Ok(Some(prepared)) => prepared,
            Ok(None) if stamina.0 == stamina.1 => return Listed::Nothing,
            Ok(None) => return Listed::Direct,
            Err(_) => return Listed::Busy,
        };
        let request = &prepared.request;
        let (before, after) = (request.before.clone(), request.after.clone());
        let advanced = before.magic().0 != after.magic().0
            || before
                .skills()
                .iter()
                .zip(after.skills())
                .any(|(before, after)| before.0 != after.0);
        let (Ok(change), Ok(revision)) = (
            TrainingChange::new(occurrence, before.clone(), after.clone(), stamina, formula),
            CharacterRevision::new(1),
        ) else {
            return Listed::Direct;
        };
        // Memory goes on as after a committed checkpoint. The revisions are decided by the save,
        // and the live state does not keep them.
        let receipt = CommittedBuildChange {
            occurrence,
            character_id: owner.character,
            original_character_revision: revision,
            committed_character_revision: revision,
            cause: request.cause,
            before,
            after,
            pruned_stance: None,
        };
        let mut next = state.clone();
        if next.commit_training_checkpoint(prepared, &receipt).is_err() {
            return Listed::Busy;
        }
        match journal.record_training(owner, change) {
            Ok(()) => {}
            Err(NotRecorded::Off) => return Listed::Direct,
            Err(NotRecorded::Ended) => return Listed::Over,
            Err(_) => return Listed::Busy,
        }
        next.train_through_the_list();
        *state = next;
        states.stamina_is_listed(actor, session, stamina.1);
        if advanced {
            journal.save_early();
        }
        Listed::Recorded
    }
}

impl ChannelSpellStates {
    fn waits_to_train(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.actors.iter().any(|(owned, played, state)| {
            *owned == actor && *played == session && state.has_training_to_flush()
        })
    }

    /// The last banked stamina and what hunting left of it. `None` while a direct write of the
    /// stamina is not settled. Stamina that grew is not in the answer.
    fn listed_stamina(&self, actor: ExactActorRef, session: GameSessionId) -> Option<(u16, u16)> {
        if self.item_uses.stamina_extension_pending(actor, session) {
            return None;
        }
        self.hunting_stamina
            .iter()
            .find_map(|state| state.spent(actor, session))
    }

    fn stamina_is_listed(&mut self, actor: ExactActorRef, session: GameSessionId, minutes: u16) {
        for state in &mut self.hunting_stamina {
            if state.activity_matches(actor, session) {
                state.bank(minutes);
            }
        }
    }
}
