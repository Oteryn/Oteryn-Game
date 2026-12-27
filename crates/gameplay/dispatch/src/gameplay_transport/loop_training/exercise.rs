use super::*;
use crate::domain::timed_item::TimedValues;
use crate::durability::character_build::BuildOccurrence;
use crate::durability::exercise_training::{
    ExerciseCheckpoint, ExerciseCommitted, ExerciseDummyKey, TrainingWeapon,
};
use crate::durability::item_timed_state::TimedDefinitionFacts;
use oteryn_gameplay_foundation::scheduled_events::{
    NEUTRAL_RATE, current_unix_micros, rates_at, scale_gain,
};
use oteryn_protocol_oteryn::loop_training::{COMMAND_TYPE_EXERCISE_TRAINING, ExerciseIntent};

pub(super) struct Run {
    trace: Option<[u8; 16]>,
    start_command_id: u64,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    weapon: [u8; 16],
    definition: TimedDefinitionFacts,
    family: usize,
    base_gain: u64,
    earned_rate: u32,
    rate_at_unix_seconds: i64,
    rate_boundary: bool,
    dummy: ItemKey,
    house_dummy: Option<ExerciseDummyKey>,
    durable: TrainingWeapon,
    spent: u32,
    next_tick: u64,
    checkpoint_due: u64,
    pending: Option<Checkpoint>,
}

/// One retained occurrence: a known receipt replaces its write request, so a
/// later readback never replays the checkpoint or accrues the same ticks again.
enum Checkpoint {
    Pending(CurrentCharacterGameplayFence, ExerciseCheckpoint),
    Committed {
        result: ExerciseCommitted,
        checkpoint_due: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Advance {
    Running,
    Stopped,
    StopDeferred,
}

impl Advance {
    fn from_running(running: bool) -> Self {
        if running {
            Self::Running
        } else {
            Self::Stopped
        }
    }

    fn after_commit_failure(
        error: &crate::durability::DurabilityError,
        stop: bool,
    ) -> Option<Self> {
        let progress = if stop {
            Self::StopDeferred
        } else {
            Self::Running
        };
        defer_exercise_commit(error).then_some(progress)
    }
}

#[cfg(test)]
pub(in crate::gameplay_transport) struct ExerciseCommitBarrier {
    pub reached: tokio::sync::Notify,
    pub resume: tokio::sync::Notify,
    pub release_before_reply: bool,
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static EXERCISE_COMMIT_BARRIER:
        (std::cell::Cell<u32>, Arc<ExerciseCommitBarrier>);
    pub(in crate::gameplay_transport) static EXERCISE_READBACK_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(in crate::gameplay_transport) static EXERCISE_SESSION_READ_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

const EXERCISE_INTERVAL_US: u64 = 2_000_000;
const MAX_EXERCISE_CATCHUP_TICKS: u32 = 30;
const EXERCISE_CHECKPOINT_US: u64 = 60_000_000;

fn exercise_interval(fast_exercise: bool) -> u64 {
    if fast_exercise {
        EXERCISE_INTERVAL_US / 2
    } else {
        EXERCISE_INTERVAL_US
    }
}

// Crystal exercise_training_weapons.lua:133-142 schedules the delay after each charge.
fn next_exercise_charge(
    due: u64,
    now: u64,
    unix_now: i64,
    ticks_left: u32,
) -> Option<(u64, i64, u32)> {
    if ticks_left == 0 {
        return None;
    }
    let elapsed = i64::try_from(now.checked_sub(due)?).ok()?;
    let tick_at = unix_now.saturating_sub(elapsed).div_euclid(1_000_000);
    let rates = rates_at(tick_at);
    Some((
        due.checked_add(exercise_interval(rates.fast_exercise))?,
        tick_at,
        rates.skill,
    ))
}

#[cfg(test)]
#[path = "exercise_cadence_tests.rs"]
mod exercise_cadence_tests;

// Crystal 201189f exercise_training_weapons.lua:1,200-203,211.
const EXERCISE_START_EXHAUST_US: u64 = 10_000_000;
impl Run {
    pub(super) fn matches_session(&self, admitted: AdmittedSession) -> Option<bool> {
        (admitted.runtime_actor == Some(self.actor) && admitted.item_fence == Some(self.fence))
            .then_some(true)
    }

    fn remaining_charges(&self) -> u32 {
        match self.pending.as_ref() {
            Some(Checkpoint::Committed { result, .. }) => result.weapon.charges,
            _ => remaining_charges(self.durable.charges, self.spent),
        }
    }

    fn latest_weapon(&self) -> &TrainingWeapon {
        match self.pending.as_ref() {
            Some(Checkpoint::Committed { result, .. }) => &result.weapon,
            _ => &self.durable,
        }
    }
}
fn remaining_charges(durable: u32, pending: u32) -> u32 {
    durable.saturating_sub(pending)
}

fn log_exercise_timing(
    trace: Option<[u8; 16]>,
    stage: &'static str,
    command_id: u64,
    owner_us: u64,
    due_owner_us: u64,
    charges: Option<u32>,
) {
    use oteryn_error_codes::{FieldValue, Level, Line};

    let Some(trace) = trace.map(super::super::format_connection_trace) else {
        return;
    };
    let mut line = Line::new(
        Level::Info,
        "gameplay_transport",
        "exercise_training_timing",
    )
    .trace(&trace)
    .field("stage", FieldValue::Token(stage))
    .field("command_id", FieldValue::U64(command_id))
    .field("owner_us", FieldValue::U64(owner_us))
    .field("due_owner_us", FieldValue::U64(due_owner_us));
    if let Some(charges) = charges {
        line = line.field("charges", FieldValue::U64(u64::from(charges)));
    }
    oteryn_error_codes::emit("oteryn-game-server", &line);
}

fn occurrence() -> Option<BuildOccurrence> {
    let mut bytes = crate::gameplay_transport::SecureIdentifiers::random::<16>()?;
    bytes[6] = (bytes[6] & 15) | 0x70;
    bytes[8] = (bytes[8] & 63) | 0x80;
    BuildOccurrence::from_bytes(bytes).ok()
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn has_exercise_run(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> bool {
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

    /// Cadence and every actor-end save share the same pending checkpoint/reconciliation owner.
    pub(in crate::gameplay_transport) async fn training_before_save(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        stop: bool,
    ) -> bool {
        // An actor-end save must settle both sides of a split checkpoint.
        self.training_before_save_bound(actor, session, stop, None)
            .await
            .is_some_and(|advance| {
                advance == Advance::Stopped || (!stop && advance == Advance::Running)
            })
    }
    pub(in crate::gameplay_transport) async fn loop_training_activity(
        &self,
        admitted: AdmittedSession,
        kind: u32,
    ) -> Option<bool> {
        use oteryn_protocol_oteryn::{
            actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING,
            loop_training::COMMAND_TYPE_OFFLINE_TRAINING_SKILLS,
            target_move::COMMAND_TYPE_FOLLOW_STATE,
            weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
        };
        if matches!(
            kind,
            COMMAND_TYPE_OFFLINE_TRAINING_SKILLS
                | COMMAND_TYPE_FOLLOW_STATE
                | COMMAND_TYPE_MANA_SHIELD_REMAINING
                | COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT
        ) {
            return Some(true);
        }
        // Exercise commands own their cadence and stop decisions after decoding.
        if kind == COMMAND_TYPE_EXERCISE_TRAINING {
            return Some(true);
        }
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return Some(true);
        };
        self.training_before_save_bound(
            actor,
            admitted.game_session_id,
            !matches!(kind, 13 | 30),
            Some(fence),
        )
        .await
        .map(|advance| advance != Advance::StopDeferred)
    }
    async fn training_before_save_bound(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        stop: bool,
        bound: Option<CurrentCharacterItemFence>,
    ) -> Option<Advance> {
        let Some(exercise) = self.states.training.exercise_session(session).await else {
            return Some(Advance::Stopped);
        };
        let mut state = exercise.lock().await;
        // Keep the run in its owner across SQL and admission deadlines. A
        // cancelled caller must leave the occurrence for the next pass.
        let Some(run) = state.run.as_mut() else {
            return Some(Advance::Stopped);
        };
        if run.actor != actor || bound.is_some_and(|fence| fence != run.fence) {
            return None;
        }
        let now = self.owner_now().get();
        let result = loop {
            let result = self.advance_exercise(run, stop, now).await;
            if stop
                && result == Some(Advance::Running)
                && run.pending.is_none()
                && run.next_tick <= now
            {
                continue;
            }
            break result;
        };
        if result == Some(Advance::Stopped) {
            self.release_house_dummy(run).await;
        }
        if matches!(result, Some(Advance::Running | Advance::Stopped)) {
            state.last_weapon = Some(run.latest_weapon().clone());
        }
        if result == Some(Advance::Stopped) {
            state.run = None;
        }
        result
    }
    async fn release_house_dummy(&self, run: &Run) {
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
    async fn advance_exercise(&self, run: &mut Run, stop: bool, now: u64) -> Option<Advance> {
        let unix_now = current_unix_micros();
        // LOOPTRAIN1-RL-CATCHUP-TICKS applies at either cadence.
        let mut ticks_left = MAX_EXERCISE_CATCHUP_TICKS;
        loop {
            let advance = self
                .advance_exercise_batch(run, stop, now, unix_now, &mut ticks_left)
                .await?;
            if advance != Advance::Running || !run.rate_boundary || run.pending.is_some() {
                return Some(advance);
            }
            run.rate_boundary = false;
        }
    }

    async fn advance_exercise_batch(
        &self,
        run: &mut Run,
        stop: bool,
        now: u64,
        unix_now: i64,
        ticks_left: &mut u32,
    ) -> Option<Advance> {
        let context = self.training_context()?;
        let permit = self.optional_spell_lane_permit().await?;
        let mut slot = self
            .revision_sequencer
            .acquire(run.fence.character_id)
            .await;
        let command = UseCommand {
            game_session_id: run.fence.game_session_id,
            command_id: 1,
            item_fence: Some(run.fence),
        };
        let qualified = self
            .training_target(
                run.actor,
                command,
                run.dummy,
                if matches!(run.family, 0 | 5) { 7 } else { 1 },
            )
            .await
            .and_then(|target| context.rates.dummies.get(&target.production_key))
            .is_some_and(|percentage| {
                context
                    .rates
                    .exercise_gain(run.family, *percentage)
                    .is_ok_and(|base| base == run.base_gain)
            });
        if matches!(run.pending, Some(Checkpoint::Committed { .. })) {
            let stop = stop && !run.rate_boundary && run.next_tick > now;
            return self.finish_exercise_checkpoint(run, stop, qualified).await;
        }
        let current = self.training_fence_durable(run.fence).await.ok()?;
        if current.is_none() && run.pending.is_none() {
            return Some(Advance::Stopped);
        }
        if qualified && run.pending.is_none() {
            let fence = current?;
            let live = self
                .root
                .read_training_weapon(
                    self.character,
                    self.holder,
                    fence,
                    run.weapon,
                    run.definition.clone(),
                )
                .await
                .ok()?;
            if live != run.durable {
                return Some(Advance::Stopped);
            }
            let build = self
                .root
                .read_character_build_state(self.character, run.fence.character_id)
                .await
                .ok()?;
            let old = if run.family == 0 {
                build.magic().0
            } else {
                build.skills()[run.family - 1].0
            };
            // At most one 60-second checkpoint interval is materialized in one cadence.
            while *ticks_left > 0 && now >= run.next_tick && run.spent < run.durable.charges {
                let due = run.next_tick;
                let (next_tick, tick_unix_seconds, rate) =
                    next_exercise_charge(due, now, unix_now, *ticks_left)?;
                if run.spent > 0 && run.earned_rate != rate {
                    // Durable receipts record one gain per charge. Bank the earlier
                    // charges before earning the first charge at the new rate.
                    run.rate_boundary = true;
                    break;
                }
                if run.spent == 0 {
                    run.rate_at_unix_seconds = tick_unix_seconds;
                }
                run.earned_rate = rate;
                run.spent += 1;
                *ticks_left -= 1;
                run.next_tick = next_tick;
                let gain = scale_gain(run.base_gain, rate).checked_mul(u64::from(run.spent))?;
                let next = oteryn_gameplay_progression::loop_training::add_gain(
                    &build,
                    &context.formula,
                    run.family,
                    gain,
                )
                .ok()?;
                log_exercise_timing(
                    run.trace,
                    "charge",
                    run.start_command_id,
                    now,
                    due,
                    Some(run.remaining_charges()),
                );
                let level = if run.family == 0 {
                    next.magic().0
                } else {
                    next.skills()[run.family - 1].0
                };
                if level != old {
                    break;
                }
            }
            let gain =
                scale_gain(run.base_gain, run.earned_rate).checked_mul(u64::from(run.spent))?;
            let level_due = if gain > 0 {
                let next = oteryn_gameplay_progression::loop_training::add_gain(
                    &build,
                    &context.formula,
                    run.family,
                    gain,
                )
                .ok()?;
                if run.family == 0 {
                    next.magic().0 != old
                } else {
                    next.skills()[run.family - 1].0 != old
                }
            } else {
                false
            };
            if !stop
                && !run.rate_boundary
                && !level_due
                && run.spent < run.durable.charges
                && now < run.checkpoint_due
            {
                return Some(Advance::Running);
            }
        }
        if run.spent == 0 && run.pending.is_none() {
            return Some(Advance::from_running(qualified && !stop));
        }
        if run.pending.is_none() {
            let event_id = *occurrence()?.as_bytes();
            let occurrence = occurrence()?;
            run.pending = Some(Checkpoint::Pending(
                current?,
                ExerciseCheckpoint {
                    occurrence,
                    event_id,
                    weapon: run.weapon,
                    definition: run.definition.clone(),
                    before: run.durable.clone(),
                    spent: run.spent,
                    family: run.family,
                    rate_at_unix_seconds: run.rate_at_unix_seconds,
                    gain_per_charge: scale_gain(run.base_gain, run.earned_rate),
                },
            ));
        }
        let Checkpoint::Pending(fence, request) = run.pending.as_ref()? else {
            return None;
        };
        let checkpoint_due = now.checked_add(EXERCISE_CHECKPOINT_US)?;
        #[cfg(test)]
        let commit_barrier = EXERCISE_COMMIT_BARRIER
            .try_with(|(remaining, barrier)| {
                let batch = remaining.get();
                remaining.set(batch.saturating_sub(1));
                (batch == 1).then(|| Arc::clone(barrier))
            })
            .ok()
            .flatten();
        #[cfg(test)]
        if let Some(barrier) = &commit_barrier {
            barrier.reached.notify_one();
            barrier.resume.notified().await;
        }
        let result = self
            .root
            .commit_exercise_training(
                self.character,
                self.holder,
                *fence,
                context,
                request.clone(),
            )
            .await;
        #[cfg(test)]
        if let Some(barrier) = &commit_barrier
            && barrier.release_before_reply
            && result.is_err()
        {
            barrier.reached.notify_one();
            barrier.resume.notified().await;
        }
        slot.observe_loop_training();
        let committed = match result {
            Ok(committed) => committed,
            Err(error) => {
                let advance = Advance::after_commit_failure(&error, stop);
                let kind = match error {
                    error if error.is_holder_unavailable() => "holder_busy",
                    crate::durability::DurabilityError::RootPassDeadlineExceeded => "deadline",
                    crate::durability::DurabilityError::CommitOutcomeUnknown => "commit_unknown",
                    crate::durability::DurabilityError::RootTaskFailed => "root_task_failed",
                    _ => "durability",
                };
                let outcome = if advance.is_some() {
                    "deferred"
                } else {
                    "disconnect"
                };
                crate::gameplay_transport::operator_event(&format!(
                    "event=exercise_commit_failed kind={kind} outcome={outcome}"
                ));
                // Retain the original pending occurrence and charges for the next pass.
                // Only a successful commit can replace it with a committed receipt.
                return advance;
            }
        };
        run.pending = Some(Checkpoint::Committed {
            result: committed,
            checkpoint_due,
        });
        #[cfg(test)]
        if let Ok(barrier) = EXERCISE_READBACK_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let stop = stop && !run.rate_boundary && run.next_tick > now;
        let finished = self.finish_exercise_checkpoint(run, stop, qualified).await;
        drop(permit);
        finished
    }

    /// Complete only the retained receipt. Failed reads keep it in the same
    /// session owner; there is no retry wait or checkpoint write in this path.
    async fn finish_exercise_checkpoint(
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
        #[cfg(test)]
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
        run.spent = 0;
        run.checkpoint_due = *checkpoint_due;
        run.pending = None;
        Some(Advance::from_running(
            !stop && qualified && run.durable.charges > 0,
        ))
    }

    pub(in crate::gameplay_transport) async fn exercise_training(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        intent: ExerciseIntent,
        weapon: Option<ItemKey>,
        dummy: Option<ItemKey>,
    ) -> Option<TrainingResult> {
        let Some(context) = self.training_context() else {
            return Some(TrainingResult::REFUSED);
        };
        let (Some(actor), Some(item)) = (admitted.runtime_actor, admitted.item_fence) else {
            return Some(TrainingResult::REFUSED);
        };
        if command.item_fence != Some(item) || self.training_fence(item).await.is_none() {
            return Some(TrainingResult::REFUSED);
        }
        let mut exercise = self
            .states
            .training
            .exercise_session(admitted.game_session_id)
            .await;
        if let ExerciseIntent::Start { .. } = intent {
            let trace = super::super::connection::diagnostic_connection_trace();
            // Serialize Starts for this session through spell save and run installation.
            // A forced spell save also stops exercise, so refuse before calling it.
            let state = self
                .states
                .training
                .exercise_session_for_start(admitted.game_session_id)
                .await;
            exercise = Some(Arc::clone(&state));
            let start = Arc::clone(&state.lock().await.start);
            let _start = start.lock().await;
            {
                if let Some(run) = &state.lock().await.run {
                    log_exercise_timing(
                        trace,
                        "reuse_running",
                        command.command_id,
                        self.owner_now().get(),
                        run.next_tick,
                        Some(run.remaining_charges()),
                    );
                    return Some(TrainingResult::REFUSED);
                }
            }
            let saved = match self
                .save_spell_training_checked(actor, admitted.game_session_id, true)
                .await
            {
                Ok(saved) => saved,
                Err(error) if error.is_holder_unavailable() => {
                    return Some(TrainingResult::REFUSED);
                }
                Err(_) => return None,
            };
            if saved == super::super::actor_spell::TrainingSave::Unknown {
                return None;
            }
            let (Some(ItemKey::Instance(weapon)), Some(dummy)) = (weapon, dummy) else {
                return Some(TrainingResult::REFUSED);
            };
            let now = self.owner_now().get();
            let mut state = state.lock().await;
            if now < state.ready_at_us {
                log_exercise_timing(
                    trace,
                    "reuse_cooldown",
                    command.command_id,
                    now,
                    state.ready_at_us,
                    None,
                );
                return Some(TrainingResult::REFUSED);
            }
            let Some(fence) = self.training_fence(item).await else {
                return Some(TrainingResult::REFUSED);
            };
            let inventory = self
                .root
                .read_item_use_inventory(self.character, self.holder, item)
                .await
                .ok()?;
            let Some(entry) = inventory
                .backpack
                .iter()
                .flat_map(|bag| &bag.entries)
                .find(|entry| entry.item.item_instance_id == weapon)
            else {
                return Some(TrainingResult::REFUSED);
            };
            let definition = entry.item.definition.clone();
            let Some(weapon_profile) = context.rates.weapons.get(&definition.production_key) else {
                return Some(TrainingResult::REFUSED);
            };
            let family = weapon_profile.family;
            let Some(target) = self
                .training_target(
                    actor,
                    command,
                    dummy,
                    if matches!(family, 0 | 5) { 7 } else { 1 },
                )
                .await
            else {
                return Some(TrainingResult::REFUSED);
            };
            let Some(base_gain) = context
                .rates
                .dummies
                .get(&target.production_key)
                .and_then(|percentage| context.rates.exercise_gain(family, *percentage).ok())
            else {
                return Some(TrainingResult::REFUSED);
            };
            let native = self.active_generation?.native_gameplay()?;
            let record = native
                .item_policy(&definition.production_key, &definition.revision_ref)?
                .record();
            let crate::content::ReferenceItemField::Known(charges) = &record.semantics.charges
            else {
                return Some(TrainingResult::REFUSED);
            };
            let crate::content::ReferenceItemField::Known(charges) = charges.count else {
                return Some(TrainingResult::REFUSED);
            };
            // Crystal 201189f data/items/items.xml:53481-53552,65926-65996. The
            // pinned native item and donor exercise profile must agree before use.
            if charges != weapon_profile.charges {
                return Some(TrainingResult::REFUSED);
            }
            let definition = TimedDefinitionFacts {
                definition,
                full: TimedValues::new(Some(charges), None).ok()?,
                lit_continuous: false,
            };
            let durable = self
                .root
                .read_training_weapon(
                    self.character,
                    self.holder,
                    fence,
                    weapon,
                    definition.clone(),
                )
                .await
                .ok()?;
            if let Some(key) = target.house_dummy {
                match self
                    .root
                    .reserve_exercise_dummy(self.character, self.holder, fence, key)
                    .await
                {
                    Ok(true) => {}
                    Ok(false) => return Some(TrainingResult::REFUSED),
                    Err(_) => return None,
                }
            }
            let stage = if state.ready_at_us != 0 || durable.charges < charges {
                "reuse"
            } else {
                "start"
            };
            let remaining = durable.charges;
            let next_tick = now.checked_add(EXERCISE_INTERVAL_US)?;
            state.ready_at_us = now.checked_add(EXERCISE_START_EXHAUST_US)?;
            state.run = Some(Run {
                actor,
                fence: item,
                weapon,
                definition,
                family,
                base_gain,
                earned_rate: NEUTRAL_RATE,
                rate_at_unix_seconds: 0,
                rate_boundary: false,
                dummy,
                house_dummy: target.house_dummy,
                durable,
                spent: 0,
                next_tick,
                trace,
                start_command_id: command.command_id,
                checkpoint_due: now.checked_add(EXERCISE_CHECKPOINT_US)?,
                pending: None,
            });
            log_exercise_timing(
                trace,
                stage,
                command.command_id,
                now,
                next_tick,
                Some(remaining),
            );
        } else {
            let advance = self
                .training_before_save_bound(
                    actor,
                    admitted.game_session_id,
                    intent == ExerciseIntent::Stop,
                    Some(item),
                )
                .await?;
            if advance == Advance::StopDeferred {
                // A retryable Stop can reply without another pass on the busy holder.
                return Some(TrainingResult::REFUSED);
            }
        }
        // Only the revision is reported, so a busy holder must not end the session.
        let root = self
            .root
            .observe_current_character(self.character, item.character_id)
            .await
            .ok()?;
        let state = match exercise {
            Some(exercise) => Some(exercise.lock_owned().await),
            None => None,
        };
        let run = state.as_ref().and_then(|state| state.run.as_ref());
        Some(TrainingResult {
            disposition: if run.is_some() { 1 } else { 2 },
            revision: root.revision.get(),
            pool_seconds: 0,
            charges: run.map_or_else(
                || {
                    state
                        .as_ref()
                        .and_then(|state| state.last_weapon.as_ref())
                        .map_or(0, |weapon| weapon.charges)
                },
                Run::remaining_charges,
            ),
        })
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #[test]
    fn exercise_start_exhaust_is_crystals_ten_seconds() {
        assert_eq!(super::EXERCISE_START_EXHAUST_US, 10_000_000);
    }

    #[test]
    fn status_charge_count_includes_uncheckpointed_ticks() {
        assert_eq!(super::remaining_charges(500, 0), 500);
        assert_eq!(super::remaining_charges(500, 1), 499);
        assert_eq!(super::remaining_charges(1, 2), 0);
    }
}

fn defer_exercise_commit(error: &crate::durability::DurabilityError) -> bool {
    error.is_holder_unavailable()
        || matches!(
            error,
            crate::durability::DurabilityError::RootPassDeadlineExceeded
        )
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod nbrel2_tests {
    use super::{Advance, defer_exercise_commit};
    use crate::durability::DurabilityError;

    #[test]
    fn nbrel2_exercise_contention_defers() {
        assert!(defer_exercise_commit(&DurabilityError::RootNotReady));
        assert!(defer_exercise_commit(
            &DurabilityError::RootPassDeadlineExceeded
        ));
    }

    #[test]
    fn busy_checkpoint_keeps_stop_retryable() {
        for error in [
            DurabilityError::RootNotReady,
            DurabilityError::RootPassDeadlineExceeded,
        ] {
            assert_eq!(
                Advance::after_commit_failure(&error, true),
                Some(Advance::StopDeferred)
            );
            assert_eq!(
                Advance::after_commit_failure(&error, false),
                Some(Advance::Running)
            );
        }
    }

    #[test]
    fn nbrel2_exercise_unknown_disconnects() {
        assert!(!defer_exercise_commit(
            &DurabilityError::CommitOutcomeUnknown
        ));
        assert!(!defer_exercise_commit(&DurabilityError::RootTaskFailed));
        assert!(!defer_exercise_commit(&DurabilityError::Unavailable));
    }
}
