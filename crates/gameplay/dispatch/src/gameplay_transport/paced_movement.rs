//! Tutorial step interception around the existing owner movement path.
use super::actor_spell::ChannelSpellStates;
use super::node_metrics::{RuntimeUser, wait_runtime};
use super::*;
use crate::foundation::MovementLocalPosition;
use std::cell::Cell;
use std::sync::{Mutex, Weak};

mod autowalk;
mod blocking;
mod cave_rope;
pub(super) mod drunk;
pub use autowalk::{AutoWalkRoute, AutoWalkTarget};
pub(super) use blocking::BlockedStepLog;
pub(super) mod monster_trap;
pub(super) mod special_movement;
mod step_in_effect;
pub(super) mod tile_mechanics;
use special_movement::DoorClose;
pub(super) use special_movement::door_step_out_destination;
pub(super) mod underwater_drown;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static FIELD_STEP_DOOR_WAIT: std::sync::Arc<tokio::sync::Notify>;
    pub(in crate::gameplay_transport) static STEP_CALLBACK_BARRIER:
        (StepCallback, std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>);
    pub(in crate::gameplay_transport) static STEP_TRADE_CHECKOUT_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(in crate::gameplay_transport) static STEP_SPITE_RESOLUTION_FAULT:
        (ExactActorRef, GameSessionId, std::cell::Cell<bool>);
    /// Parks a STEP between its lane-entry drain and its detached preflight.
    pub(in crate::gameplay_transport) static STEP_PREFLIGHT_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[derive(Clone, Copy)]
pub(super) enum MovementWitness {
    Follow(ExactActorRef, MovementPositionSnapshot),
    ForcedPush(ExactActorRef, MovementPositionSnapshot),
}

impl MovementWitness {
    pub(super) fn is_current(
        self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        mover: ExactActorRef,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> bool {
        let (witness, expected, observer, target) = match self {
            Self::Follow(target, expected) => (target, expected, mover, target),
            Self::ForcedPush(pusher, expected) => (pusher, expected, pusher, mover),
        };
        !states.is_dead(witness)
            && (runtime.contains_live_creature(witness)
                || runtime
                    .visible_players_and_npcs()
                    .players
                    .iter()
                    .any(|player| player.actor == witness))
            && runtime.read_actor_position(witness) == Ok(expected)
            && !states.player_hidden_from(runtime, observer, target, now)
    }
}

/// Every holder FIFO ticket one STEP takes, at lane entry and in its detached
/// preflight. A source boss publication may need the holder to reconcile its
/// receipt, so both are released before either publication wait; a later busy
/// refusal queues again at the FIFO tail.
#[derive(Default)]
struct StepTickets<'r> {
    lane: Option<super::AdmissionRetryBudget<'r>>,
    preflight: Option<super::AdmissionRetryBudget<'r>>,
}

impl StepTickets<'_> {
    fn release_all(&mut self) {
        for retry in [&mut self.lane, &mut self.preflight].into_iter().flatten() {
            drop(retry.waiter.take());
        }
    }
}

pub(super) struct PlayerBundleDoors<'a> {
    facts: &'a crate::map::facts::BundleFacts,
    level: Option<u32>,
}

impl crate::map::floor::CellBlocker for PlayerBundleDoors<'_> {
    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.facts.doors_block_player(cell, self.level.unwrap_or(0))
    }

    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        matches!(requirement, crate::map::door::DoorEntryRequirement::Level(required)
            if self.level.is_some_and(|level| level >= required))
    }
}

pub(super) fn player_bundle_doors<'a>(
    facts: &'a crate::map::facts::BundleFacts,
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> PlayerBundleDoors<'a> {
    PlayerBundleDoors {
        facts,
        level: states
            .get(runtime, actor, session)
            .map(|state| state.character_facts().level),
    }
}

use crate::foundation::MovementPositionSnapshot;

#[derive(Default)]
pub(super) struct StepPublications {
    pending: std::sync::Mutex<Vec<PendingStepPublication>>,
    active: std::sync::Mutex<Vec<(ExactActorRef, GameSessionId)>>,
    drain_finished: tokio::sync::Notify,
}

struct StepDrain<'a> {
    publications: &'a StepPublications,
    key: (ExactActorRef, GameSessionId),
}

impl Drop for StepDrain<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.publications.active.lock() {
            active.retain(|key| *key != self.key);
        }
        self.publications.drain_finished.notify_waiters();
    }
}

impl StepPublications {
    pub(super) fn forget_session(&self, session: GameSessionId) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.retain(|step| step.session != session);
        }
    }

    /// A same-session resume takes over the character session's pending door closes: a
    /// close is keyed by actor and character session, never by the transport it began on.
    /// Its other phases belonged to the replaced transport and are dropped as before.
    /// The caller holds the spell states that carry `generation`, so no drain interleaves.
    /// Returns the blocked-source portal steps whose quest callback never ran, as
    /// `(callback index, origin, entered)`: the replaced transport can no longer drain them,
    /// so the caller returns the actor to its origin before control is restored.
    pub(super) fn resume(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> Vec<(usize, MovementPositionSnapshot, MovementPositionSnapshot)> {
        let mut stranded = Vec::new();
        let Ok(mut pending) = self.pending.lock() else {
            return stranded;
        };
        for step in pending
            .iter_mut()
            .filter(|step| step.actor == actor && step.session == session)
        {
            if step.generation != generation
                && step.phase <= StepCallback::Quest
                && let (Some((callback, _)), Some(origin)) = (step.blocked_callback, step.origin)
            {
                stranded.push((callback, origin, step.translated));
                step.blocked_callback = None;
            }
            if step.generation != generation
                && step.phase <= StepCallback::Door
                && step.doorway.is_some()
            {
                step.kind = PublicationKind::DepartedDoor;
                step.phase = StepCallback::Door;
                step.generation = generation;
                step.blocked_callback = None;
            }
        }
        stranded
    }
}

struct RewardStepReceipt {
    deadline: Option<tokio::time::Instant>,
    outcome: Mutex<Option<StepOutcome>>,
}

#[derive(Clone)]
pub(super) struct PendingStepPublication {
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    pub(super) generation: u64,
    pub(super) origin: Option<MovementPositionSnapshot>,
    pub(super) translated: MovementPositionSnapshot,
    pub(super) at: MovementPositionSnapshot,
    reward_receipt: Option<Weak<RewardStepReceipt>>,
    blocked_callback: Option<(usize, u64)>,
    kind: PublicationKind,
    /// The departed doorway as it read at the commit; its close acts on this identity only.
    doorway: Option<special_movement::DepartedDoorway>,
    now: u64,
    optional_pvp: Option<bool>,
    phase: StepCallback,
    /// The submitted Dawnport trial whose live install is still owed.
    trial: Option<Box<super::vocation_choice::RetainedNpcVocation>>,
}

#[derive(Clone, Copy)]
enum PublicationKind {
    Step(StepDirection),
    /// A USE's departed-door close deferred by a busy holder; it has no later phase.
    DepartedDoor,
}

/// The phases in drain order.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum StepCallback {
    Local,
    RottenMovement,
    PersonalStepIn,
    SourceWorld,
    Primal,
    Rotten,
    Echo,
    Door,
    Citizen,
    Soulpit,
    Quest,
    Grizzly,
    Dawnport,
    Cake,
    Cyclopedia,
    Speed,
    Done,
}

/// Why a pending STEP publication was not drained. Its phase stays pending either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepDrainError {
    /// A guarded phase met a busy holder; retry outside the lane through the FIFO.
    HolderBusy(super::HolderBusy),
    /// Another drain is active, or the step's owner state is unavailable.
    Unavailable,
}

enum StepDrainResult {
    Complete(Option<MovementPositionSnapshot>),
    HolderBusy(super::HolderBusy),
    RetrySql,
    DrainActive,
    /// A departed-door close whose character session lost control stays pending until
    /// a resume adopts it or the session ends ([`StepPublications::forget_session`]).
    Parked,
}

struct StepAcknowledgement {
    outcome: StepOutcome,
    duration: Duration,
    reward_receipt: Option<Arc<RewardStepReceipt>>,
}

impl StepAcknowledgement {
    fn take_reward_outcome(&mut self) -> Option<StepOutcome> {
        let receipt = self.reward_receipt.take()?;
        let mut outcome = receipt.outcome.lock().ok()?;
        outcome.take()
    }

    fn finish(
        mut self,
        observed: Option<Option<WorldSpatialObservation>>,
    ) -> (StepOutcome, Option<Duration>) {
        let mut outcome = self.take_reward_outcome().unwrap_or(self.outcome);
        if let Some(observed) = observed {
            outcome.moved_to = observed;
        }
        (outcome, Some(self.duration))
    }
}

impl Drop for StepAcknowledgement {
    fn drop(&mut self) {
        // A cancelled or answered STEP can no longer publish reward transport.
        let _ = self.take_reward_outcome();
    }
}

/// Output is written at the physical translation, before an acknowledgement,
/// cancellation or intervening turn can prevent resuming its original guards.
pub(super) struct StepPublication<'a> {
    herald: Option<crate::content::bosses::activity_template::herald::HeraldRedFloors>,
    moved: &'a mut Option<StepAcknowledgement>,
    recollect_from: &'a mut Option<(MovementPositionSnapshot, u64)>,
    /// A repeated ground read keeps the spell lane until the step is published.
    keep_lane: bool,
    transport_generation: u64,
    actor: ExactActorRef,
    session: GameSessionId,
    origin: Option<MovementPositionSnapshot>,
    direction: StepDirection,
    now: u64,
    optional_pvp: Option<bool>,
    hicks: bool,
    blocked_callback: Option<(MovementLocalPosition, usize, u64)>,
    ordinary_input: Cell<bool>,
    deadline: Option<tokio::time::Instant>,
}

impl StepPublication<'_> {
    /// The detached read ended before any movement or gameplay write.
    pub(super) fn recollect_from_origin(&mut self) {
        *self.recollect_from = self
            .origin
            .map(|origin| (origin, self.transport_generation));
    }

    pub(super) fn recollects(&self) -> bool {
        self.recollect_from.is_some()
    }

    pub(super) fn keeps_lane(&self) -> bool {
        self.keep_lane
    }

    pub(super) fn reserve(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) -> Result<(), crate::movement::MovementError> {
        use crate::movement::MovementError;
        let mut pending = owner
            .states
            .step_publications
            .pending
            .lock()
            .map_err(|_| MovementError::NotQualified)?;
        pending.retain(|step| {
            step.actor.runtime_scope() != runtime.binding().runtime_scope()
                || runtime
                    .player_control_facts(step.actor, step.session)
                    .is_ok_and(|facts| {
                        states.current_cooldown_transport(step.actor, step.session, step.generation)
                            || (facts.control_loss.is_some() && step.parks_door_close())
                    })
        });
        if pending
            .iter()
            .any(|step| step.actor == self.actor && step.session == self.session)
        {
            return Err(MovementError::CapacityExceeded);
        }
        pending
            .try_reserve(1)
            .map_err(|_| MovementError::CapacityExceeded)?;
        // Reserve runs in the physical commit turn. The push witness refers
        // to the origin and will no longer be current after translation.
        self.ordinary_input
            .set(!runtime.forced_player_step_current(self.actor, self.session));
        Ok(())
    }

    pub(super) fn stage(
        &mut self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        translated: MovementPositionSnapshot,
        duration: Duration,
        field_receipt_pending: bool,
    ) {
        if let Some(source) = self.herald {
            owner.stage_herald_red_floor_step(
                runtime,
                states,
                source,
                self.actor,
                self.session,
                translated,
            );
        }
        let reward_step = self.ordinary_input.get()
            && self.origin.is_some_and(|origin| {
                let from = origin.position();
                let to = translated.position();
                let (dx, dy) = self.direction.delta();
                super::soul_war_world::is_reward_gate_cell(to)
                    && from.floor == to.floor
                    && from.x.checked_add(dx) == Some(to.x)
                    && from.y.checked_add(dy) == Some(to.y)
            });
        let mut step = PendingStepPublication {
            actor: self.actor,
            session: self.session,
            generation: states.cooldown_transport_generation(self.actor, self.session),
            origin: self.origin,
            translated,
            at: translated,
            reward_receipt: None,
            blocked_callback: self.blocked_callback.and_then(|(source, callback, key)| {
                (source == translated.position()).then_some((callback, key))
            }),
            kind: PublicationKind::Step(self.direction),
            doorway: self
                .origin
                .map(|origin| owner.departed_doorway(origin.position())),
            now: self.now,
            optional_pvp: self.optional_pvp,
            phase: StepCallback::Local,
            trial: None,
        };
        if self.hicks {
            drunk::speech(owner, runtime, self.actor, self.session, self.origin);
        }
        owner.states.quest_callbacks.retire_koshei_visit(
            runtime,
            self.actor,
            self.session,
            Some(translated.position()),
        );
        owner.states.chat.close_out_of_range(runtime, self.session);
        if !field_receipt_pending {
            step.apply_local(owner, runtime, states);
        }
        let outcome = StepOutcome {
            disposition: StepDisposition::Moved,
            moved_to: owner.wire_observation(runtime, step.at.position()),
        };
        let reward_receipt = reward_step.then(|| {
            Arc::new(RewardStepReceipt {
                deadline: self.deadline,
                outcome: Mutex::new(Some(outcome)),
            })
        });
        step.reward_receipt = reward_receipt.as_ref().map(Arc::downgrade);
        *self.moved = Some(StepAcknowledgement {
            outcome,
            duration,
            reward_receipt,
        });
        // The slot was reserved under this same runtime turn before translation.
        owner
            .states
            .step_publications
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(step);
        states.owner_wake.notify_one();
    }
}

impl StepPublications {
    pub(super) fn contains(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.pending.lock().is_ok_and(|pending| {
            pending
                .iter()
                .any(|step| step.actor == actor && step.session == session)
        })
    }

    /// Keep the trial about to commit on its STEP: a drain cancelled after the commit then
    /// resumes with the live install. `false` when the STEP is gone.
    pub(super) fn retain_trial(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        trial: &super::vocation_choice::RetainedNpcVocation,
    ) -> bool {
        self.pending.lock().is_ok_and(|mut pending| {
            pending
                .iter_mut()
                .find(|step| {
                    step.actor == actor
                        && step.session == session
                        && step.phase == StepCallback::Dawnport
                })
                .map(|step| step.trial = Some(Box::new(trial.clone())))
                .is_some()
        })
    }
}

impl PendingStepPublication {
    /// A departed-door close is keyed by its character session: a control loss parks
    /// it for the resume instead of dropping it with the lost transport.
    fn parks_door_close(&self) -> bool {
        self.doorway.is_some_and(|doorway| doorway.has_door())
    }

    fn same_step(&self, other: &Self) -> bool {
        self.actor == other.actor
            && self.session == other.session
            && self.generation == other.generation
            && self.translated == other.translated
    }

    pub(super) fn reward_is_current(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        states: &ChannelSpellStates,
    ) -> bool {
        self.with_current_reward(owner, states, |_, _| Some(()))
            .is_some()
    }

    fn with_current_reward<T>(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        states: &ChannelSpellStates,
        publish: impl FnOnce(&mut Self, &mut StepOutcome) -> Option<T>,
    ) -> Option<T> {
        if self.at != self.translated
            || !states.current_cooldown_transport(self.actor, self.session, self.generation)
            || crate::durability::holder_deadline()
                .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
        {
            return None;
        }
        let receipt = self.reward_receipt.as_ref()?;
        let mut pending = owner.states.step_publications.pending.lock().ok()?;
        let queued = pending.iter_mut().find(|queued| {
            queued.same_step(self)
                && queued.origin == self.origin
                && queued.at == self.translated
                && queued.phase == StepCallback::SourceWorld
                && queued
                    .reward_receipt
                    .as_ref()
                    .is_some_and(|other| other.ptr_eq(receipt))
        })?;
        let receipt = receipt.upgrade()?;
        let mut outcome = receipt.outcome.lock().ok()?;
        if receipt
            .deadline
            .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
        {
            return None;
        }
        publish(queued, outcome.as_mut()?)
    }

    /// Commit `proof` as the STEP's reward relocation. `Err(proof)` hands the proof back
    /// when the receipt is no longer current, so the caller can commit it as an ordinary
    /// source step; `Ok(false)` means the commit itself failed.
    pub(super) fn commit_reward<P: crate::foundation::SourceStepCommitProof>(
        &mut self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        proof: P,
    ) -> Result<bool, P> {
        let mut proof = Some(proof);
        let at = self.with_current_reward(owner, states, |queued, outcome| {
            let at = runtime.commit_source_step(proof.take()?).ok()?;
            queued.at = at;
            queued.phase = StepCallback::Primal;
            outcome.moved_to = owner.wire_observation(runtime, at.position());
            Some(at)
        });
        if let Some(at) = at {
            self.at = at;
            self.phase = StepCallback::Primal;
            return Ok(true);
        }
        proof.map_or(Ok(false), Err)
    }

    fn apply_local(
        &mut self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
    ) {
        // Gift of Life counts only battle time; a committed step into a protection
        // zone ends the battle interval.
        if super::actor_spell::qualified_protection_zone(
            runtime,
            owner.movement_cells(),
            self.actor,
        ) == Some(true)
            && let Some(player) = states.get_mut(runtime, self.actor, self.session)
        {
            player.clear_wheel_gift_battle(self.now);
        }
        super::primal_pods::step(
            owner,
            runtime,
            states,
            self.actor,
            self.session,
            self.now / 1000,
        );
        if self.at == self.translated
            && let Some(arrival) = owner.man_in_the_cave_step(
                runtime,
                self.actor,
                self.session,
                self.at,
                states,
                self.now,
            )
        {
            self.at = arrival;
        }
        if let Some(map) = owner.bundle_map() {
            states.stage_special_movement_step(
                runtime,
                map,
                self.actor,
                self.session,
                self.now,
                self.origin.map(|origin| origin.position()),
                self.at.position(),
                self.optional_pvp,
            );
            states.stage_underwater_step(
                runtime,
                self.actor,
                self.session,
                self.now,
                self.origin
                    .is_some_and(|origin| underwater_drown::underwater(map, origin.position())),
                underwater_drown::underwater(map, self.at.position()),
            );
        }
        if self
            .origin
            .is_some_and(|origin| origin.position() != self.at.position())
        {
            states
                .encounter_phases
                .step_timed(runtime, self.actor, self.session, self.now / 1_000);
        }
        self.phase = StepCallback::RottenMovement;
    }
}

/// The answer of a step whose time ran out. A step that moved nothing met a busy store, not an
/// obstacle: it is parked like a refused holder, so an autowalk repeats it instead of ending.
fn step_at_deadline(moved: Option<StepAcknowledgement>) -> (StepOutcome, Option<Duration>) {
    moved.map_or_else(
        || {
            operator_event("event=step_rejected_operation_deadline");
            super::park_command(super::HolderBusy::deadline());
            (StepOutcome::rejected(), None)
        },
        |acknowledgement| acknowledgement.finish(None),
    )
}

/// [`step_at_deadline`] of a step that moved nothing, for the movement owners outside this file.
pub(super) fn unmoved_step_at_deadline() -> (StepOutcome, Option<Duration>) {
    step_at_deadline(None)
}

/// Whether a step whose read another owner overtook reads again: at once the first time, and
/// behind the backoff when owners keep overtaking it.
async fn repeats_overtaken_read(
    retry: &AdmissionRetryBudget<'_>,
    overtaken_before: &mut bool,
) -> bool {
    if std::mem::replace(overtaken_before, true) {
        retry.retries_changed_snapshot().await
    } else {
        retry.repeats_changed_snapshot_at_once()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn ordinary_paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        expected: Option<crate::foundation::MovementPositionSnapshot>,
        witness: Option<MovementWitness>,
    ) -> (StepOutcome, Option<Duration>) {
        // A node parses this content while it boots. A test process has no boot, and its first
        // step would parse it while the step holds the database connection.
        #[cfg(test)]
        let _ = super::load_step_content();
        let deadline = operation_deadline(COMMAND_HOLDER_WINDOW);
        let mut moved = None;
        let result = within_operation(deadline, async {
            let mut retry = None;
            let mut overtaken = false;
            let mut expected = expected;
            let mut expected_generation = None;
            loop {
                let mut recollect_from = None;
                let result = self
                    .ordinary_paced_step_at(
                        actor,
                        session,
                        direction,
                        expected,
                        expected_generation,
                        witness,
                        &mut moved,
                        &mut recollect_from,
                    )
                    .await;
                let Some((origin, generation)) = recollect_from else {
                    return result;
                };
                let retry =
                    retry.get_or_insert_with(|| AdmissionRetryBudget::for_command(self.root));
                if moved.is_some() {
                    return result;
                }
                if !repeats_overtaken_read(retry, &mut overtaken).await {
                    // Other owners overtook every read: the tile itself refused nothing.
                    return step_at_deadline(None);
                }
                // Requalify the entire read against the same physical step. A
                // new transport, follow position or translation stays stale.
                expected = Some(origin);
                expected_generation = Some(generation);
            }
        })
        .await;
        result.unwrap_or_else(|_| step_at_deadline(moved))
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the movement command and committed acknowledgement have distinct inputs"
    )]
    async fn ordinary_paced_step_at(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        expected: Option<MovementPositionSnapshot>,
        expected_generation: Option<u64>,
        witness: Option<MovementWitness>,
        moved: &mut Option<StepAcknowledgement>,
        recollect_from: &mut Option<(MovementPositionSnapshot, u64)>,
    ) -> (StepOutcome, Option<Duration>) {
        // Ownership of this Channel is no longer proven: it takes no step until it is again.
        if self.states.owner_copies.holds() {
            let busy = super::HolderBusy::deadline();
            return super::park_step(busy);
        }
        let settled = match self.settle_step_publications_outcome(actor, session).await {
            Ok(settled) => settled,
            Err(busy) => {
                return super::park_step(busy);
            }
        };
        if !settled {
            operator_event("event=step_rejected_pending_publication");
            return (StepOutcome::rejected(), None);
        }
        if !self.resume_dawnport_departure(actor, session).await {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_dawnport");
            return (StepOutcome::rejected(), None);
        }
        let source_map_initialized = self.ensure_source_map_initialized().await;
        // DEATH-2 §4.2: a dead player takes no input until its respawn.
        if self.states.spell_states.lock().await.is_dead(actor) {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_dead");
            return (StepOutcome::rejected(), None);
        }
        use crate::movement::{CardinalStep, MovementError};
        // Drain the preceding spell turn and any pending boss publication
        // before preflight. The preflight may itself wait for a busy holder.
        let mut tickets = StepTickets::default();
        loop {
            let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
                crate::gameplay_transport::CheckoutOutcome::Acquired(permit) => permit,
                // A retained writer met a busy holder; its lane is released. Queue once
                // through the FIFO within the command's window.
                crate::gameplay_transport::CheckoutOutcome::Busy(_)
                    if tickets
                        .lane
                        .get_or_insert_with(|| AdmissionRetryBudget::for_command(self.root))
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await =>
                {
                    continue;
                }
                crate::gameplay_transport::CheckoutOutcome::Busy(busy) => {
                    return super::park_step(busy);
                }
                crate::gameplay_transport::CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    #[cfg(test)]
                    eprintln!("M25 movement preflight rejected at {}", line!());
                    operator_event("event=step_rejected_lane");
                    return (StepOutcome::rejected(), None);
                }
            };
            let publishing = self.source_boss_publishing(session);
            drop(permit);
            if !publishing {
                break;
            }
            tickets.release_all();
            if !self.wait_source_boss_publication(session).await {
                operator_event("event=step_rejected_source_boss_publication");
                return (StepOutcome::rejected(), None);
            }
        }
        #[cfg(test)]
        if let Ok(barrier) = STEP_PREFLIGHT_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let (position, generation) = {
            let (runtime, states) = self
                .root
                .without_holder_reservation(self.runtime_with_spell_states())
                .await;
            (
                runtime.read_actor_position(actor).ok(),
                states.cooldown_transport_generation(actor, session),
            )
        };
        if position.is_some_and(|at| self.make_believe_awaits_arrival(session, at.position())) {
            operator_event("event=step_rejected_make_believe");
            return (StepOutcome::rejected(), None);
        }
        let source_refusal: Option<std::borrow::Cow<'_, str>> = if !source_map_initialized {
            Some("event=step_rejected_source_map".into())
        } else {
            match super::loop_move::reconcile_cask_collision(self).await {
                super::CheckoutOutcome::Acquired(()) => None,
                super::CheckoutOutcome::Busy(busy) => return super::park_step(busy),
                super::CheckoutOutcome::Failed(error) => {
                    Some(format!("event=step_rejected_cask_collision error={error:?}").into())
                }
            }
        };
        if let Some(event) = source_refusal {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event(&event);
            return (StepOutcome::rejected(), None);
        }
        if let Err(error) = self
            .refresh_pvp_locks_for_step(actor, session, generation)
            .await
        {
            if let Some(busy) = super::checkout_outcome(&error) {
                return super::park_step(busy);
            }
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_pvp_locks");
            return (StepOutcome::rejected(), None);
        }
        self.refresh_cyclopedia_speed(actor, session).await;
        let equipment = self.read_movement_equipment(actor, session).await;
        // Source-qualified blood callbacks also need this read without optional
        // field capability 30. This is only checkout routing; the locked owner
        // still proves the current runtime pin and exact scoped Ground custody.
        let herald = self
            .herald_activity_room()
            .await
            .and_then(|room| room.herald_red_floors());
        let needs_field_pass = herald.is_some()
            || self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_some_and(|native| {
                    self.bundle_map().is_none()
                        || self
                            .required_capabilities
                            .effective()
                            .binary_search(&30)
                            .is_ok()
                        || native.qualifies_soul_war_callbacks(native.source_digest())
                });
        use super::connection::AdmissionRefusal::{Rejected, Unavailable};
        use crate::durability::CheckoutOutcome;
        let source_doors = self
            .rooms()
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some());
        // Field ingress cannot qualify without its registered field-step room
        // (field_step_ingress.rs); such Worlds keep the ordinary STEP owner.
        let field_step_room = self.rooms().gate_field_step_ingress().is_some();
        let needs_objects = needs_field_pass || (!source_doors && self.bundle_map().is_none());
        let optional_pvp = match self.observe_special_movement_policy(actor, session).await {
            Ok(policy) => policy,
            Err(busy) => {
                return super::park_step(busy);
            }
        };
        let erayo_approach = self.bundle_map().zip(position).filter(|(map, origin)| {
            super::quest_callbacks::erayo::is_hut_approach(map, origin.position())
        });
        let (permit, mut runtime, mut states, objects, field_pass, erayo_ring) = loop {
            let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
                CheckoutOutcome::Acquired(permit) => permit,
                CheckoutOutcome::Busy(_)
                    if tickets
                        .preflight
                        .get_or_insert_with(|| AdmissionRetryBudget::for_command(self.root))
                        .retries_unavailable(Unavailable)
                        .await =>
                {
                    continue;
                }
                CheckoutOutcome::Busy(busy) => {
                    return super::park_step(busy);
                }
                CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    operator_event("event=step_rejected_lane");
                    return (StepOutcome::rejected(), None);
                }
            };
            if herald.is_some() && !Box::pin(self.drain_herald_floor_reset(&permit)).await {
                return movement_failure(MovementError::NotQualified);
            }
            // A boss reservation may have begun during detached preflight.
            if self.source_boss_publishing(session) {
                drop(permit);
                tickets.release_all();
                if !self.wait_source_boss_publication(session).await {
                    operator_event("event=step_rejected_source_boss_publication");
                    return (StepOutcome::rejected(), None);
                }
                continue;
            }
            let erayo_ring = if erayo_approach.is_some() {
                self.erayo_ring(session).await
            } else {
                Ok(false)
            };
            let Ok(runtime) = self.runtime.try_lock() else {
                drop(permit);
                let wait = wait_runtime(RuntimeUser::Step);
                drop(
                    self.root
                        .without_holder_reservation(self.runtime.lock())
                        .await,
                );
                wait.over();
                continue;
            };
            let Ok(states) = self.states.spell_states.try_lock() else {
                drop((runtime, permit));
                drop(
                    self.root
                        .without_holder_reservation(self.states.spell_states.lock())
                        .await,
                );
                continue;
            };
            // The commit of an earlier cast, item or training is still open: the step waits for
            // it instead of being refused. The connection's own ticks settle the others; the
            // training checkpoint has only its background owner, which gives way to this very
            // command, so the step settles it.
            if !states.is_dead(actor)
                && let Some(kind) = states.pending_spell_commit_kind(actor, session)
            {
                drop((states, runtime, permit));
                let retry = tickets
                    .preflight
                    .get_or_insert_with(|| AdmissionRetryBudget::for_command(self.root));
                match Box::pin(self.await_pending_commit(actor, session, kind, retry)).await {
                    Ok(()) => continue,
                    Err(busy) => return super::park_step(busy),
                }
            }
            let objects = if needs_objects {
                match self.door.try_lock() {
                    Ok(objects) => Some(objects),
                    Err(_) => {
                        drop((states, runtime, permit));
                        #[cfg(test)]
                        let _ = FIELD_STEP_DOOR_WAIT.try_with(|waiting| waiting.notify_one());
                        // Wait for the preceding door owner without retaining
                        // any other guard or issuing a durability pass.
                        drop(self.root.without_holder_reservation(self.door.lock()).await);
                        continue;
                    }
                }
            } else {
                None
            };
            let snow = self.bundle_map().is_some_and(|map| {
                runtime
                    .read_actor_position(actor)
                    .is_ok_and(|origin| special_movement::snow_at(map, origin.position()))
            });
            // Decided for this step before a connection is taken: only a step that may meet a
            // blood listener, a cloak-blood cell or a player field reads the ground.
            let no_ground_read = herald.is_none()
                && self.bundle_map().is_some()
                && (!field_step_room
                    || (states.cloak_blood_cells.is_empty()
                        && !self
                            .active_generation
                            .and_then(|active| active.native_gameplay())
                            .is_some_and(|native| {
                                super::soul_war_callbacks::qualifies_source(&runtime, native)
                            })))
                && self
                    .required_capabilities
                    .effective()
                    .binary_search(&30)
                    .is_err();
            let pass = if (needs_field_pass && !no_ground_read) || snow {
                // The fallback field path cannot use a pass for an unknown origin.
                // Avoid parking its asynchronous return ahead of the door callback.
                let cells = self.movement_cells();
                if !snow
                    && !crate::movement::source_floor_change::is_source_profile(cells)
                    && runtime.read_actor_position(actor).is_ok_and(|origin| {
                        let at = origin.position();
                        matches!(
                            cells.spell_tiles().lookup(
                                cells.scope(),
                                crate::content::LogicalCell {
                                    x: at.x,
                                    y: at.y,
                                    z: i32::from(at.floor),
                                },
                            ),
                            Err(crate::content::SpellTileLookupError::Unknown)
                        )
                    })
                {
                    CheckoutOutcome::Failed(Rejected)
                } else {
                    match self.checkout_field_step_pass().checkout_outcome() {
                        CheckoutOutcome::Acquired(pass) => CheckoutOutcome::Acquired(pass),
                        CheckoutOutcome::Busy(busy) => CheckoutOutcome::Busy(busy),
                        CheckoutOutcome::Failed(error) => {
                            crate::gameplay_transport::report_checkout_failure(&error);
                            CheckoutOutcome::Failed(Rejected)
                        }
                    }
                }
            } else {
                CheckoutOutcome::Failed(Rejected)
            };
            let busy = match pass {
                CheckoutOutcome::Acquired(pass) => {
                    break (permit, runtime, states, objects, Ok(pass), erayo_ring);
                }
                CheckoutOutcome::Failed(refusal) => {
                    break (permit, runtime, states, objects, Err(refusal), erayo_ring);
                }
                CheckoutOutcome::Busy(busy) => busy,
            };
            drop((objects, states, runtime, permit));
            let retry = tickets
                .preflight
                .get_or_insert_with(|| super::AdmissionRetryBudget::for_command(self.root));
            if !retry.retries_unavailable(Unavailable).await {
                return super::park_step(busy);
            }
        };
        // A periodic condition turn may finish while this step waits for the
        // lane or Channel locks. Sample time only after acquiring its owners;
        // field entry must not predate the condition predecessor it observes.
        let now = self.owner_now().get();
        // Every refusal below returns the field holder observably, after the
        // Channel guards: a dropped pass returns it only after this task yields,
        // so the session's next non-blocking checkout would find it busy.
        if runtime.note_rotten_movement_time(now).is_err() {
            operator_event("event=step_rejected_movement kind=NotQualified");
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            drop((objects, states, runtime, permit));
            let _ = Self::return_unused_field_step_pass(field_pass).await;
            return (StepOutcome::rejected(), None);
        }
        // USE-AUTOWALK-1: a relocation (even away and back) invalidates the queued step.
        // Compare while holding the same owner lock as the movement commit.
        if witness
            .is_some_and(|witness| !witness.is_current(&runtime, &states, actor, self.owner_now()))
            || states.is_dead(actor)
            || expected_generation.is_some_and(|expected| expected != generation)
            || !states.current_cooldown_transport(actor, session, generation)
            || position.is_none()
            || runtime.read_actor_position(actor).ok() != position
            || expected.is_some_and(|expected| {
                runtime.borrow_movement_position().read(actor) != Ok(expected)
            })
        {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_stale_position");
            drop((objects, states, runtime, permit));
            let _ = Self::return_unused_field_step_pass(field_pass).await;
            return (StepOutcome::rejected(), None);
        }
        if states.has_pending_spell_commit(actor, session) {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_pending_spell");
            drop((objects, states, runtime, permit));
            let _ = Self::return_unused_field_step_pass(field_pass).await;
            return (StepOutcome::rejected(), None);
        }
        states.settle_wear_before_movement(
            &mut runtime,
            self.movement_cells(),
            actor,
            session,
            now,
        );
        let cardinal = match direction {
            StepDirection::North => CardinalStep::North,
            StepDirection::East => CardinalStep::East,
            StepDirection::South => CardinalStep::South,
            StepDirection::West => CardinalStep::West,
            StepDirection::NorthEast => CardinalStep::NorthEast,
            StepDirection::SouthEast => CardinalStep::SouthEast,
            StepDirection::SouthWest => CardinalStep::SouthWest,
            StepDirection::NorthWest => CardinalStep::NorthWest,
        };
        // Resolve steering before any direction-dependent field/floor read. Pass
        // this same frozen `now` to the common movement owner after preflight.
        let cardinal = match if runtime.forced_player_step_current(actor, session) {
            Ok(cardinal)
        } else {
            states.drome_step_direction(&runtime, actor, session, now, cardinal)
        } {
            Ok(direction) => direction,
            Err(MovementError::Blocked) => {
                drop((objects, states, runtime, permit));
                let _ = Self::return_unused_field_step_pass(field_pass).await;
                return (
                    StepOutcome {
                        disposition: StepDisposition::Blocked,
                        moved_to: None,
                    },
                    None,
                );
            }
            Err(_) => {
                operator_event("event=step_rejected_drome");
                drop((objects, states, runtime, permit));
                let _ = Self::return_unused_field_step_pass(field_pass).await;
                return (StepOutcome::rejected(), None);
            }
        };
        let direction = match cardinal {
            CardinalStep::North => StepDirection::North,
            CardinalStep::East => StepDirection::East,
            CardinalStep::South => StepDirection::South,
            CardinalStep::West => StepDirection::West,
            CardinalStep::NorthEast => StepDirection::NorthEast,
            CardinalStep::SouthEast => StepDirection::SouthEast,
            CardinalStep::SouthWest => StepDirection::SouthWest,
            CardinalStep::NorthWest => StepDirection::NorthWest,
        };
        let (direction, hicks) = if runtime.forced_player_step_current(actor, session) {
            (direction, false)
        } else {
            drunk::admitted_direction(&mut runtime, &states, actor, session, direction, now)
        };
        let cardinal = match direction {
            StepDirection::North => CardinalStep::North,
            StepDirection::East => CardinalStep::East,
            StepDirection::South => CardinalStep::South,
            StepDirection::West => CardinalStep::West,
            StepDirection::NorthEast => CardinalStep::NorthEast,
            StepDirection::SouthEast => CardinalStep::SouthEast,
            StepDirection::SouthWest => CardinalStep::SouthWest,
            StepDirection::NorthWest => CardinalStep::NorthWest,
        };
        // Check live doors and the entrant's level per candidate cell, including
        // floor changes and teleport landings.
        let (none, bundle_doors, entry_doors);
        let blocking: &dyn crate::map::floor::CellBlocker = if source_doors {
            none = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
            &none
        } else if let Some(map) = self.bundle_map() {
            bundle_doors = player_bundle_doors(&map.facts, &states, &runtime, actor, session);
            &bundle_doors
        } else if let Some(objects) = objects.as_deref() {
            entry_doors = objects.blocking_cells().clone();
            &entry_doors
        } else {
            operator_event("event=step_rejected_source_map");
            return (StepOutcome::rejected(), None);
        };
        let pvp_blocking = super::pvp_live::PvpBlocker {
            inner: blocking,
            cells: self.movement_cells(),
            blocked: super::pvp_live::pz_blocked(&states, actor, session, self.owner_now()),
        };
        let origin = runtime.read_actor_position(actor).ok();
        let mut callback_portals = super::quest_callbacks::CallbackPortals {
            inner: &pvp_blocking,
            map: self.bundle_map(),
            callbacks: self.callback_content(),
            blocked_callback: None,
        };
        let blocked_callback = origin.and_then(|origin| {
            use crate::content::{CollisionClass, LogicalCell};
            let map = self.bundle_map()?;
            let position = origin.position();
            let (dx, dy) = cardinal.delta();
            let source = MovementLocalPosition {
                x: position.x.checked_add(dx)?,
                y: position.y.checked_add(dy)?,
                floor: position.floor,
            };
            let cells = self.movement_cells();
            let cell = LogicalCell {
                x: source.x,
                y: source.y,
                z: source.floor.into(),
            };
            if cells.index().lookup(cells.scope(), cell) != Ok(CollisionClass::Blocked) {
                return None;
            }
            let (callback, key) = callback_portals.blocked_step(source)?;
            let landing = super::quest_callbacks::blocked_step_destination(callback)?;
            if special_movement::ghost_swimming_blocked(&runtime, map, actor, landing) {
                return None;
            }
            let doors = crate::map::floor::BundleDoors(&map.facts);
            crate::map::floor::prepare_scripted_quest_teleport_facing(
                &runtime,
                cells,
                actor,
                session,
                origin,
                landing,
                pvp_blocking.blocked,
                &doors,
                None,
                callback.effects.scripted_teleport,
            )
            .ok()?;
            Some((source, callback, key))
        });
        callback_portals.blocked_callback = blocked_callback;
        let blocked_callback = blocked_callback.and_then(|(source, callback, key)| {
            self.callback_content()
                .iter()
                .position(|candidate| std::ptr::eq(candidate, callback))
                .map(|index| (source, index, key))
        });
        let door_access = PlayerDoorAccess {
            inner: &callback_portals,
            level: states
                .get(&runtime, actor, session)
                .map(|state| state.character_facts().level),
            states: &self.states,
            session,
        };
        let raid_access = super::raid_live_world::PaleCountBlocker {
            inner: &door_access,
            closed_lair: self.bundle_map().and_then(|_| {
                super::raid_live_world::PaleCountBlocker::closed_lair_from(
                    states.pale_count_access,
                    runtime.binding().scope_generation(),
                    origin.map(|origin| origin.position()),
                )
            }),
        };
        let blocking: &dyn crate::map::floor::CellBlocker = &raid_access;
        let equipped_speed_delta = equipment
            .as_ref()
            .and_then(|read| read.current_delta(&runtime, &states, actor, session));
        // Environmental StepIn callbacks survive both a missing optional field
        // capability and loss of volatile MINT hints on owner reconstruction.
        // The reader and Item writer still prove actual scoped Ground custody.
        let native_blood_listener = field_step_room
            && self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_some_and(|native| {
                    super::soul_war_callbacks::qualifies_source(&runtime, native)
                });
        // Crystal swimming.lua:26-30 sends a ghost back before applying the outfit.
        if let (Some(map), Some(origin)) = (self.bundle_map(), origin)
            && runtime
                .actor_staff_visibility(actor)
                .is_ok_and(|(ghost, _, _)| ghost)
            && crate::map::floor::prepare_bundle_step(
                &runtime,
                self.movement_cells(),
                actor,
                session,
                origin,
                cardinal,
                false,
                blocking,
            )
            .is_ok_and(|step| special_movement::swimming_at(map, step.destination()))
        {
            self.states.tutorial_sessions.notice(
                session,
                oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(
                    "You cannot enter the water while in ghost mode.".into(),
                ),
            );
            drop((states, runtime, objects, permit));
            let _ = Self::return_unused_field_step_pass(field_pass).await;
            return (
                StepOutcome {
                    disposition: StepDisposition::Blocked,
                    moved_to: None,
                },
                None,
            );
        }
        #[cfg(test)]
        {
            use std::sync::atomic::Ordering::Relaxed;
            let commit_time = self.states.test_step_commit_time.swap(0, Relaxed);
            if commit_time != 0 {
                self.states.test_owner_time.store(commit_time, Relaxed);
            }
        }
        let ordinary_step = herald.is_none()
            && self.bundle_map().is_some()
            && !native_blood_listener
            && !(field_step_room
                && origin.is_some_and(|origin| {
                    states.cloak_blood_ingress_needed(
                        &runtime,
                        self.movement_cells(),
                        actor,
                        session,
                        origin,
                        cardinal,
                        blocking,
                    )
                }))
            && self
                .required_capabilities
                .effective()
                .binary_search(&30)
                .is_err();
        use super::actor_spell::field_step_ingress::FieldStepTurn;
        let mut turn = Some(FieldStepTurn {
            permit,
            runtime,
            states,
            objects,
        });
        let mut publication = StepPublication {
            herald,
            moved,
            recollect_from,
            keep_lane: expected_generation.is_some(),
            transport_generation: generation,
            actor,
            session,
            origin,
            direction,
            now,
            optional_pvp,
            hicks,
            blocked_callback,
            ordinary_input: Cell::new(false),
            deadline: crate::durability::holder_deadline(),
        };
        let erayo_entry = erayo_approach.filter(|(_, origin)| {
            turn.as_ref().is_some_and(|current| {
                crate::map::floor::prepare_bundle_step(
                    &current.runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    *origin,
                    cardinal,
                    false,
                    blocking,
                )
                .is_ok_and(|step| step.destination() == super::quest_callbacks::erayo::stairs())
            })
        });
        let outcome = if let Some((map, origin)) = erayo_entry
            && erayo_ring != Ok(true)
            && let Some(current) = turn.as_mut()
            && current.states.native_actor_invisible(
                &current.runtime,
                actor,
                Some(session),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now),
            ) != Some(true)
        {
            drop(field_pass);
            if erayo_ring.is_err() {
                Err(MovementError::Blocked)
            } else {
                (|| {
                    publication.reserve(self, &current.runtime, &current.states)?;
                    let step = super::actor_spell::actor_movement::prepare_bundle_player_step(
                        &current.runtime,
                        &current.states,
                        self.movement_cells(),
                        actor,
                        session,
                        now,
                        cardinal,
                        blocking,
                        equipped_speed_delta,
                        &|| self.owner_now().get(),
                    )?;
                    if step.proof().destination() != super::quest_callbacks::erayo::stairs() {
                        return Err(MovementError::Blocked);
                    }
                    let duration = step.duration();
                    let arrived = self.eject_erayo_visitor(
                        &mut current.runtime,
                        actor,
                        session,
                        origin,
                        map,
                        blocking,
                    )?;
                    publication.stage(
                        self,
                        &mut current.runtime,
                        &mut current.states,
                        arrived,
                        duration,
                        false,
                    );
                    Ok((arrived, duration))
                })()
            }
        } else if ordinary_step {
            let snow = self
                .bundle_map()
                .zip(origin)
                .is_some_and(|(map, origin)| special_movement::snow_at(map, origin.position()));
            let mut pass = Some(field_pass);
            if !snow && pass.as_ref().is_some_and(Result::is_ok) {
                let Some(previous) = turn.take() else {
                    operator_event("event=step_rejected_movement kind=NotQualified");
                    return (StepOutcome::rejected(), None);
                };
                let predecessor = previous.permit.read_fence();
                let object_revision = previous.objects.as_ref().map(|objects| objects.revision());
                let expected_state = previous
                    .states
                    .get(&previous.runtime, actor, session)
                    .cloned();
                let generation = previous
                    .states
                    .cooldown_transport_generation(actor, session);
                drop(previous);
                if let Some(pass) = pass.take()
                    && Self::return_unused_field_step_pass(pass).await.is_err()
                {
                    operator_event("event=step_rejected_field_pass_return");
                    return (StepOutcome::rejected(), None);
                }
                let Ok(current) = FieldStepTurn::try_resume(self, &predecessor, object_revision)
                else {
                    // Another owner had a guard for a moment: the step is read and tried again.
                    publication.recollect_from_origin();
                    operator_event("event=step_rejected_stale_position");
                    return (StepOutcome::rejected(), None);
                };
                if current.runtime.read_actor_position(actor).ok() != origin
                    || !current
                        .states
                        .current_cooldown_transport(actor, session, generation)
                    || current.states.get(&current.runtime, actor, session)
                        != expected_state.as_ref()
                {
                    publication.recollect_from_origin();
                    operator_event("event=step_rejected_stale_position");
                    return (StepOutcome::rejected(), None);
                }
                turn = Some(current);
            }
            let Some(current) = turn.as_mut() else {
                unreachable!("ordinary step retains the physical turn");
            };
            self.step_without_field_ingress(
                current,
                pass.and_then(Result::ok),
                actor,
                session,
                now,
                cardinal,
                blocking,
                equipped_speed_delta,
                Some(&mut publication),
            )
            .await
        } else {
            self.step_with_field_publication(
                &mut turn,
                field_pass,
                actor,
                session,
                now,
                cardinal,
                blocking,
                equipped_speed_delta,
                witness,
                Some(&mut publication),
            )
            .await
        };
        if let Err(error) = outcome {
            if publication.recollects() {
                operator_event("event=step_rejected_read_overtaken");
                return (StepOutcome::rejected(), None);
            }
            blocking::report(
                &self.states.blocked_step_log,
                &error,
                &pvp_blocking,
                origin,
                cardinal,
            );
            if hicks
                && matches!(
                    error,
                    MovementError::Blocked
                        | MovementError::Cell(
                            crate::content::static_cell_engine::StaticCellEngineError::Absent
                        )
                )
                && let Some(current) = turn.as_ref()
            {
                drunk::speech(self, &current.runtime, actor, session, origin);
            }
            return movement_failure(error);
        }
        drop(turn);
        drop(tickets);
        // The committed STEP stands: a lane still busy after the queued retries leaves the
        // floor reset to the next Herald STEP's fail-closed drain; a failed checkout is
        // reported, never erased.
        if herald.is_some() {
            match self.spell_lane_permit().await {
                Ok(permit) => {
                    let _ = Box::pin(self.drain_herald_floor_reset(&permit)).await;
                }
                Err(crate::durability::DurabilityError::HolderBusy(_)) => {}
                Err(error) => crate::gameplay_transport::report_checkout_failure(&error),
            }
        }
        let reward_step = moved
            .as_ref()
            .is_some_and(|ack| ack.reward_receipt.is_some());
        let mut observed = None;
        let mut portal_refused = false;
        if let Ok(Some(at)) = super::without_command_parking(
            self.drain_step_publication_for_command(actor, session, reward_step),
        )
        .await
        {
            let runtime = self.runtime.lock().await;
            if runtime.read_actor_position(actor) == Ok(at) {
                portal_refused = origin.is_some_and(|start| {
                    start.position() == at.position()
                        && (blocked_callback
                            .and_then(|(_, index, _)| self.callback_content().get(index))
                            .is_some_and(
                                oteryn_gameplay_quests::quest::world_callbacks::marapur_dive,
                            )
                            || self.is_mimar_floor_step(start.position(), cardinal))
                });
                observed = Some(self.wire_observation(&runtime, at.position()));
            }
        }
        moved.take().map_or_else(
            || {
                operator_event("event=step_rejected_movement kind=NotQualified");
                (StepOutcome::rejected(), None)
            },
            |acknowledgement| {
                let (mut outcome, duration) = acknowledgement.finish(observed);
                if portal_refused {
                    outcome.disposition = StepDisposition::Blocked;
                    outcome.moved_to = None;
                }
                (outcome, duration)
            },
        )
    }

    /// Drain every pending publication of this actor. This is the one retry point for
    /// its lane-held callbacks: a busy holder is retried here through the holder FIFO
    /// with the lane released. `false` leaves the remainder pending for a later drain.
    pub(super) async fn settle_step_publications(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        matches!(
            self.settle_step_publications_outcome(actor, session).await,
            Ok(true)
        )
    }

    async fn settle_step_publications_outcome(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<bool, super::HolderBusy> {
        let mut retry = None;
        loop {
            let finished = self.states.step_publications.drain_finished.notified();
            match self.try_drain_step_publication(actor, session).await {
                Some(StepDrainResult::Complete(_)) => {
                    if !self.states.step_publications.contains(actor, session) {
                        return Ok(true);
                    }
                }
                Some(StepDrainResult::DrainActive) => {
                    self.root.without_holder_reservation(finished).await;
                }
                Some(StepDrainResult::HolderBusy(busy)) => {
                    let budget =
                        retry.get_or_insert_with(|| AdmissionRetryBudget::for_command(self.root));
                    // The attempt released the drain, lane and Channel locks.
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(busy);
                    }
                }
                Some(StepDrainResult::RetrySql) => {
                    let budget =
                        retry.get_or_insert_with(|| AdmissionRetryBudget::for_command(self.root));
                    if !budget.retries_changed_snapshot().await {
                        return Ok(false);
                    }
                }
                Some(StepDrainResult::Parked) | None => return Ok(false),
            }
        }
    }

    /// A USE committed a movement whose departed-door close met a busy holder. The close
    /// is recorded under the movement's identity (its committed snapshot revision) and
    /// drained by [`Self::settle_step_publications`]; the movement itself is never replayed.
    pub(super) async fn defer_departed_door(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        doorway: special_movement::DepartedDoorway,
        committed: MovementPositionSnapshot,
    ) {
        let generation = self
            .states
            .spell_states
            .lock()
            .await
            .cooldown_transport_generation(actor, session);
        let step = PendingStepPublication {
            actor,
            session,
            generation,
            origin: None,
            translated: committed,
            at: committed,
            reward_receipt: None,
            blocked_callback: None,
            kind: PublicationKind::DepartedDoor,
            doorway: Some(doorway),
            now: self.owner_now().get(),
            optional_pvp: None,
            phase: StepCallback::Door,
            trial: None,
        };
        if let Ok(mut pending) = self.states.step_publications.pending.lock() {
            pending.push(step);
        }
    }

    /// Drain only this actor's exact committed translation. Short owner turns
    /// publish each completed phase before another await can cancel the drain.
    pub(super) async fn drain_step_publication(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<MovementPositionSnapshot>, StepDrainError> {
        self.drain_step_publication_for_command(actor, session, false)
            .await
    }

    async fn drain_step_publication_for_command(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        wait_for_reward: bool,
    ) -> Result<Option<MovementPositionSnapshot>, StepDrainError> {
        let mut retry = None;
        loop {
            let finished = self.states.step_publications.drain_finished.notified();
            match self.try_drain_step_publication(actor, session).await {
                Some(StepDrainResult::Complete(at)) => return Ok(at),
                Some(StepDrainResult::HolderBusy(busy)) => {
                    // This attempt has released its drain and lane. Reuse
                    // the STEP's deadline while waiting for the holder FIFO.
                    if !wait_for_reward
                        || !retry
                            .get_or_insert_with(|| AdmissionRetryBudget::for_command(self.root))
                            .retries_unavailable(AdmissionRefusal::Unavailable)
                            .await
                    {
                        return Err(StepDrainError::HolderBusy(busy));
                    }
                }
                // A periodic drain may have taken the gate STEP while its
                // command was awaiting field publication. Keep the receipt live.
                Some(StepDrainResult::DrainActive) if wait_for_reward => {
                    self.root.without_holder_reservation(finished).await;
                }
                Some(StepDrainResult::RetrySql) if wait_for_reward => {
                    if !retry
                        .get_or_insert_with(|| AdmissionRetryBudget::for_command(self.root))
                        .retries_changed_snapshot()
                        .await
                    {
                        return Err(StepDrainError::Unavailable);
                    }
                }
                Some(
                    StepDrainResult::DrainActive
                    | StepDrainResult::Parked
                    | StepDrainResult::RetrySql,
                )
                | None => return Err(StepDrainError::Unavailable),
            }
        }
    }

    async fn try_drain_step_publication(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<StepDrainResult> {
        let Some(mut step) = self
            .states
            .step_publications
            .pending
            .lock()
            .ok()?
            .iter()
            .find(|step| step.actor == actor && step.session == session)
            .cloned()
        else {
            return Some(StepDrainResult::Complete(None));
        };
        let publications = &self.states.step_publications;
        let _drain = {
            let key = (actor, session);
            let mut active = publications.active.lock().ok()?;
            if active.contains(&key) {
                return (step.phase == StepCallback::Door || step.reward_receipt.is_some())
                    .then_some(StepDrainResult::DrainActive);
            }
            active.push(key);
            StepDrain { publications, key }
        };
        // Normal lane entry resolves the field/spite/cloak receipts first.
        {
            let _permit = match self.try_spell_lane_permit().await.checkout_outcome() {
                crate::gameplay_transport::CheckoutOutcome::Acquired(permit) => permit,
                crate::gameplay_transport::CheckoutOutcome::Busy(busy) => {
                    return Some(StepDrainResult::HolderBusy(busy));
                }
                _ => {
                    if step.phase > StepCallback::Quest {
                        return None;
                    }
                    let (index, _) = step.blocked_callback?;
                    let callback = self.callback_content().get(index)?;
                    let origin = step.origin?;
                    let at = self
                        .rollback_blocked_quest_step(
                            actor,
                            session,
                            step.generation,
                            origin,
                            step.translated,
                            callback,
                        )
                        .await;
                    if at.position() != origin.position() {
                        return None;
                    }
                    publications
                        .pending
                        .lock()
                        .ok()?
                        .retain(|other| !other.same_step(&step));
                    return Some(StepDrainResult::Complete(Some(at)));
                }
            };
            let wait = wait_runtime(RuntimeUser::Step);
            let mut runtime = wait.held(self.runtime.lock().await);
            let mut states = self.states.spell_states.lock().await;
            let mut pending = self.states.step_publications.pending.lock().ok()?;
            let Some(current) = pending.iter_mut().find(|current| current.same_step(&step)) else {
                return Some(StepDrainResult::Complete(None));
            };
            let control_lost = match runtime.player_control_facts(actor, session) {
                Ok(facts) => Some(facts.control_loss.is_some()),
                // The character session ended: nothing can resume its close.
                Err(_) => None,
            };
            if control_lost == Some(true) && current.parks_door_close() {
                return Some(StepDrainResult::Parked);
            }
            if control_lost != Some(false)
                || !states.current_cooldown_transport(actor, session, step.generation)
            {
                pending.retain(|other| !other.same_step(&step));
                return Some(StepDrainResult::Complete(None));
            }
            if runtime.read_actor_position(actor) != Ok(current.at) {
                // A receipt owner can relocate this actor during resolution.
                // The committed origin still owns its close/quest callbacks.
                current.at = runtime.read_actor_position(actor).ok()?;
            }
            if current.phase == StepCallback::Local {
                current.apply_local(self, &mut runtime, &mut states);
            }
            step = current.clone();
        }
        loop {
            if crate::durability::holder_deadline()
                .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
            {
                return None;
            }
            // Writer callbacks acquire their own short lane turn. A guarded
            // callback that needs a queued retry leaves this phase pending.
            let guarded = matches!(
                step.phase,
                StepCallback::RottenMovement
                    | StepCallback::Primal
                    | StepCallback::Rotten
                    | StepCallback::Door
                    | StepCallback::Soulpit
                    | StepCallback::Quest
                    | StepCallback::Grizzly
                    | StepCallback::Cake
            );
            if step.phase == StepCallback::Done {
                let runtime = self
                    .root
                    .without_holder_reservation(self.runtime.lock())
                    .await;
                if step.parks_door_close()
                    && runtime
                        .player_control_facts(actor, session)
                        .is_ok_and(|facts| facts.control_loss.is_some())
                {
                    return Some(StepDrainResult::Parked);
                }
                self.states.chat.close_out_of_range(&runtime, session);
                publications
                    .pending
                    .lock()
                    .ok()?
                    .retain(|other| !other.same_step(&step));
                return Some(StepDrainResult::Complete(Some(step.at)));
            }
            let mut parked = false;
            let mut retry_sql = false;
            let mut phase_busy = None;
            let callback = Box::pin(async {
                #[cfg(test)]
                if let Ok(Some(barrier)) = STEP_CALLBACK_BARRIER.try_with(|(phase, barrier)| {
                    (*phase == step.phase).then(|| std::sync::Arc::clone(barrier))
                }) {
                    barrier.0.notify_one();
                    barrier.1.notified().await;
                }
                let phase = match step.phase {
                    StepCallback::Local | StepCallback::Done => return None,
                    StepCallback::RottenMovement => {
                        let permit = crate::gameplay_transport::flag_lane_checkout(
                            self.try_spell_lane_permit().await.checkout_outcome(),
                        )?;
                        match self.resolve_rotten_movement_callbacks(&permit).await {
                            // A callback with a known non-busy failure keeps its own
                            // source cursor; the committed STEP continues as before.
                            Ok(_) => {}
                            // Keep this phase pending; the drain retries it through the FIFO.
                            Err(busy) => {
                                super::flag_busy(busy);
                                return None;
                            }
                        }
                        StepCallback::PersonalStepIn
                    }
                    StepCallback::PersonalStepIn => {
                        self.apply_personal_step_in_effects(actor, session, step.at)
                            .await?;
                        StepCallback::SourceWorld
                    }
                    StepCallback::SourceWorld => {
                        if let Err(busy) =
                            super::soul_war_world::committed_step(self, &mut step).await
                        {
                            phase_busy = Some(busy);
                            return None;
                        }
                        StepCallback::Primal
                    }
                    StepCallback::Primal => {
                        let permit = crate::gameplay_transport::flag_lane_checkout(
                            self.try_spell_lane_permit().await.checkout_outcome(),
                        )?;
                        super::primal_callbacks::step_in(
                            self, &permit, actor, session, step.at, step.now,
                        )
                        .await;
                        StepCallback::Rotten
                    }
                    StepCallback::Rotten => {
                        let permit = crate::gameplay_transport::flag_lane_checkout(
                            self.try_spell_lane_permit().await.checkout_outcome(),
                        )?;
                        super::rotten_blood_callbacks::step_in(
                            self, &permit, actor, session, step.at, step.now,
                        )
                        .await;
                        StepCallback::Echo
                    }
                    StepCallback::Echo => {
                        super::echo_warden::step_in(self, actor, session, step.now / 1000).await;
                        StepCallback::Door
                    }
                    StepCallback::Door => {
                        let permit = crate::gameplay_transport::flag_lane_checkout(
                            self.try_spell_lane_permit().await.checkout_outcome(),
                        )?;
                        if let Some(doorway) = step.doorway.filter(|doorway| doorway.has_door()) {
                            match self
                                .close_departed_door(
                                    &permit,
                                    actor,
                                    session,
                                    doorway,
                                    step.translated.revision(),
                                )
                                .await
                            {
                                Ok(DoorClose::Done) => {}
                                Ok(DoorClose::Busy(busy)) => {
                                    super::flag_busy(busy);
                                    return None;
                                }
                                Ok(DoorClose::Parked) => {
                                    parked = true;
                                    return None;
                                }
                                Ok(DoorClose::RetrySql) => {
                                    retry_sql = true;
                                    return None;
                                }
                                Err(busy) => {
                                    super::flag_busy(busy);
                                    return None;
                                }
                            }
                        }
                        match step.kind {
                            PublicationKind::Step(_) if step.blocked_callback.is_some() => {
                                StepCallback::Quest
                            }
                            PublicationKind::Step(_) => StepCallback::Citizen,
                            PublicationKind::DepartedDoor => StepCallback::Done,
                        }
                    }
                    StepCallback::Citizen => {
                        if let (Some(origin), PublicationKind::Step(direction)) =
                            (step.origin, step.kind)
                        {
                            match self
                                .citizen_step(actor, session, direction, origin, step.at)
                                .await
                            {
                                Ok(at) => step.at = at,
                                Err(busy) => {
                                    phase_busy = Some(busy);
                                    return None;
                                }
                            }
                        }
                        StepCallback::Soulpit
                    }
                    StepCallback::Soulpit => {
                        let permit = crate::gameplay_transport::flag_lane_checkout(
                            self.try_spell_lane_permit().await.checkout_outcome(),
                        )?;
                        if step.origin.is_some() {
                            step.at = self
                                .soulpit_lobby_step(&permit, actor, session, step.at)
                                .await;
                        }
                        StepCallback::Quest
                    }
                    StepCallback::Quest => {
                        let permit = crate::gameplay_transport::flag_lane_checkout(
                            self.try_spell_lane_permit().await.checkout_outcome(),
                        )?;
                        if let Some(origin) = step.origin {
                            if let Some((index, key)) = step.blocked_callback {
                                let callback = self.callback_content().get(index)?;
                                step.at = self
                                    .step_blocked_quest_callback(
                                        &permit,
                                        actor,
                                        session,
                                        origin,
                                        step.translated,
                                        (callback, key),
                                    )
                                    .await;
                            } else {
                                step.at = self
                                    .daily_variant_step(&permit, actor, session, origin, step.at)
                                    .await?;
                                step.at = self
                                    .step_quest_callback(&permit, actor, session, origin, step.at)
                                    .await;
                            }
                        }
                        StepCallback::Grizzly
                    }
                    StepCallback::Grizzly => {
                        let permit = crate::gameplay_transport::flag_lane_checkout(
                            self.try_spell_lane_permit().await.checkout_outcome(),
                        )?;
                        if let Some(origin) = step.origin {
                            step.at = self
                                .step_grizzly_boss(&permit, actor, session, origin, step.at)
                                .await;
                        }
                        StepCallback::Dawnport
                    }
                    StepCallback::Dawnport => {
                        if step.origin.is_some() {
                            self.dawnport_trial_step(actor, session, step.at, step.trial.take())
                                .await?;
                        }
                        StepCallback::Cake
                    }
                    StepCallback::Cake => {
                        let permit = crate::gameplay_transport::flag_lane_checkout(
                            self.try_spell_lane_permit().await.checkout_outcome(),
                        )?;
                        if step.origin.is_some() {
                            self.cake_errand_step(&permit, actor, session, step.at)
                                .await;
                        }
                        StepCallback::Cyclopedia
                    }
                    StepCallback::Cyclopedia => {
                        self.cyclopedia_step(actor, session, step.at).await;
                        StepCallback::Speed
                    }
                    StepCallback::Speed => {
                        self.refresh_cyclopedia_speed(actor, session).await;
                        StepCallback::Done
                    }
                };
                Some(phase)
            });
            let next = if guarded {
                match super::without_holder_wait(async { Ok(callback.await) }).await {
                    Ok(phase) => phase,
                    Err(busy) => return Some(StepDrainResult::HolderBusy(busy)),
                }
            } else {
                callback.await
            };
            if let Some(busy) = phase_busy {
                return Some(StepDrainResult::HolderBusy(busy));
            }
            if parked {
                return Some(StepDrainResult::Parked);
            }
            if retry_sql {
                return Some(StepDrainResult::RetrySql);
            }
            let next = next?;
            if step.phase == next {
                // Reward relocation published this phase in its commit turn.
                continue;
            }
            step.phase = next;
            let mut pending = self.states.step_publications.pending.lock().ok()?;
            pending
                .iter_mut()
                .find(|other| other.same_step(&step))?
                .clone_from(&step);
        }
    }
}

pub(super) fn movement_failure(
    error: crate::movement::MovementError,
) -> (StepOutcome, Option<Duration>) {
    use crate::movement::MovementError;
    match error {
        MovementError::Blocked
        | MovementError::Cell(crate::content::static_cell_engine::StaticCellEngineError::Absent) => {
            (
                StepOutcome {
                    disposition: StepDisposition::Blocked,
                    moved_to: None,
                },
                None,
            )
        }
        error => {
            // Only the closed variant name is operator evidence; payloads can
            // contain actor/cell facts and must never enter this event.
            operator_event(match error {
                MovementError::Actor(_) => "event=step_rejected_movement kind=Actor",
                MovementError::SnapshotMismatch => {
                    "event=step_rejected_movement kind=SnapshotMismatch"
                }
                MovementError::ContextMismatch => {
                    "event=step_rejected_movement kind=ContextMismatch"
                }
                MovementError::ScopeMismatch => "event=step_rejected_movement kind=ScopeMismatch",
                MovementError::CoordinateOverflow => {
                    "event=step_rejected_movement kind=CoordinateOverflow"
                }
                MovementError::Cell(_) => "event=step_rejected_movement kind=Cell",
                MovementError::Blocked => "event=step_rejected_movement kind=Blocked",
                MovementError::CapacityExceeded => {
                    "event=step_rejected_movement kind=CapacityExceeded"
                }
                MovementError::NotQualified => "event=step_rejected_movement kind=NotQualified",
            });
            (StepOutcome::rejected(), None)
        }
    }
}

#[cfg(test)]
#[test]
fn nbroute_step_rejections_have_closed_schema_operator_evidence() -> Result<(), &'static str> {
    use std::collections::BTreeMap;

    let source = include_str!("paced_movement.rs");
    let (body, _) = source
        .split_once("\n#[cfg(test)]\n#[test]\nfn nbroute_step_rejections")
        .ok_or("production body")?;
    let (owner, _) = include_str!("mod.rs")
        .split_once("\nfn detect_parked_command")
        .ok_or("parked step helper")?;
    let (_, park_step) = owner
        .rsplit_once("\nfn park_step(")
        .ok_or("parked step helper")?;
    assert!(park_step.contains("park_command(busy);"));
    assert!(park_step.contains("(StepOutcome::rejected(), None)"));
    assert!(!park_step.contains("operator_event("));
    // q115 train 2 adds the Make-Believe arrival wait as a terminal step rejection.
    assert_eq!(body.matches("StepOutcome::rejected()").count(), 23);
    assert_eq!(body.matches("operator_event(").count(), 23);

    // A parked attempt carries a rejection-shaped placeholder. The command owner
    // consumes the park and retries it, so only terminal exits emit a rejection.
    let terminal_placeholder = "StepOutcome::rejected()";
    let parked_placeholder = "return super::park_step(busy)";
    let placeholder = "<step exit>";
    let template = body
        .replace(parked_placeholder, "<parked step><step exit>")
        .replace(terminal_placeholder, placeholder);
    let (exits, tail) = template.rsplit_once(placeholder).ok_or("step exits")?;
    assert!(!tail.contains("event=step_rejected_"));
    let mut parked = 0;
    let mut terminal = BTreeMap::new();
    let mut source_refusal = false;
    for branch in exits.split(placeholder) {
        let diagnostics = branch.matches("operator_event(").count();
        let mut events = Vec::new();
        for suffix in branch.split("event=step_rejected_").skip(1) {
            let name = suffix
                .split(|c: char| !c.is_ascii_lowercase() && c != '_')
                .next()
                .ok_or("step rejection event")?;
            assert!(!name.is_empty());
            events.push(name);
        }
        if branch.ends_with("<parked step>") {
            assert_eq!(diagnostics, 0, "parking is not a terminal rejection");
            if !events.is_empty() {
                assert!(branch.contains("let source_refusal"));
                assert_eq!(events, ["source_map"]);
                source_refusal = true;
            }
            parked += 1;
        } else {
            assert_eq!(diagnostics, 1, "every terminal exit must emit diagnostics");
            if source_refusal {
                assert!(branch.contains("operator_event(&event)"));
                assert_eq!(events, ["cask_collision"]);
                events.push("source_map");
                source_refusal = false;
            } else {
                assert!(
                    !events.is_empty(),
                    "terminal rejection without a closed event"
                );
                assert!(events.iter().all(|event| *event == events[0]));
                events.truncate(1);
            }
            for event in events {
                *terminal.entry(event).or_insert(0) += 1;
            }
        }
    }
    assert!(!source_refusal);
    assert_eq!(parked, 9);
    assert_eq!(
        terminal,
        BTreeMap::from([
            ("cask_collision", 1),
            ("dawnport", 1),
            ("dead", 1),
            ("drome", 1),
            ("field_pass_return", 1),
            ("lane", 2),
            ("make_believe", 1),
            ("movement", 4),
            ("operation_deadline", 1),
            ("pending_publication", 1),
            ("pending_spell", 1),
            ("read_overtaken", 1),
            ("pvp_locks", 1),
            ("source_boss_publication", 2),
            ("source_map", 2),
            ("stale_position", 3),
        ])
    );
    assert!(include_str!("field_step_ingress.rs").contains("event=step_rejected_holder_busy"));
    // The source-owned Rotten movement-time check adds one closed refusal.
    assert_eq!(
        body.matches("runtime.note_rotten_movement_time(now).is_err()")
            .count(),
        1
    );
    Ok(())
}

pub(super) struct PlayerDoorAccess<'a> {
    pub(super) inner: &'a dyn crate::map::floor::CellBlocker,
    pub(super) level: Option<u32>,
    pub(super) states: &'a channel_states::ChannelSessionStates,
    pub(super) session: GameSessionId,
}

impl crate::map::floor::CellBlocker for PlayerDoorAccess<'_> {
    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.states.quest_callbacks.source_boss_blocks_entry(cell) || self.inner.blocks(cell)
    }

    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        self.states
            .admits_door_requirement(self.session, self.level, requirement)
    }

    fn admits_blocked_native_transition(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.admits_blocked_native_transition(cell)
    }

    fn owns_native_transition(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.owns_native_transition(cell)
    }

    fn suppresses_native_teleport(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.suppresses_native_teleport(cell)
            || u16::try_from(cell.x)
                .ok()
                .zip(u16::try_from(cell.y).ok())
                .zip(i8::try_from(cell.z).ok())
                .is_some_and(|((x, y), z)| {
                    // Uncomposed source maps still carry static donor teleport attributes.
                    oteryn_gameplay_world_change::rotating_passage::passages()
                        .iter()
                        .any(|passage| passage.gates.iter().any(|gate| gate.entry == (x, y, z)))
                })
    }
}

impl channel_states::ChannelSessionStates {
    pub(super) fn door_storage_met(&self, session: GameSessionId, action: u16) -> bool {
        self.quest_sessions.lock().ok().is_some_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|quest| quest.copy.as_ref())
                .is_some_and(|copy| copy.meets_door_storage(action))
        })
    }

    pub(super) fn admits_door_requirement(
        &self,
        session: GameSessionId,
        level: Option<u32>,
        requirement: crate::map::door::DoorEntryRequirement,
    ) -> bool {
        use crate::map::door::DoorEntryRequirement;
        match requirement {
            DoorEntryRequirement::MissingAction => false,
            // Crystal walkback.lua sends players and tutors back, but no staff above them.
            DoorEntryRequirement::WalkBack => self.staff_world.is_staff(session),
            DoorEntryRequirement::Level(required) => level.is_some_and(|level| level >= required),
            DoorEntryRequirement::Storage(action) => self.door_storage_met(session, action),
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod reward_step_receipt_tests {
    use super::*;

    fn moved(y: i32) -> StepOutcome {
        StepOutcome {
            disposition: StepDisposition::Moved,
            moved_to: Some(WorldSpatialObservation {
                content_generation: [1; 32],
                actor_position: ActorPosition {
                    x: 33621,
                    y,
                    floor: 10,
                },
            }),
        }
    }

    fn gate_step() -> (StepAcknowledgement, Arc<RewardStepReceipt>) {
        let outcome = moved(31416);
        let receipt = Arc::new(RewardStepReceipt {
            deadline: None,
            outcome: Mutex::new(Some(outcome)),
        });
        let ack = StepAcknowledgement {
            outcome,
            duration: Duration::from_millis(100),
            reward_receipt: Some(Arc::clone(&receipt)),
        };
        (ack, receipt)
    }

    #[test]
    fn cancelled_gate_step_closes_the_receipt_even_for_a_drain_holding_it()
    -> Result<(), &'static str> {
        let (ack, receipt) = gate_step();
        drop(ack);
        assert!(receipt.outcome.lock().map_err(|_| "receipt")?.is_none());
        Ok(())
    }

    #[test]
    fn gate_step_deadline_reports_the_committed_landing_exactly_once() -> Result<(), &'static str> {
        for y in [31411, 31417] {
            let (ack, receipt) = gate_step();
            *receipt.outcome.lock().map_err(|_| "receipt")? = Some(moved(y));
            assert_eq!(
                ack.finish(None),
                (moved(y), Some(Duration::from_millis(100)))
            );
            assert!(receipt.outcome.lock().map_err(|_| "receipt")?.is_none());
        }
        Ok(())
    }
}

#[cfg(test)]
#[tokio::test]
async fn a_step_out_of_time_is_parked_so_an_autowalk_repeats_it() {
    let parked = super::detect_parked_command(async { step_at_deadline(None) }).await;
    assert!(
        parked.is_err(),
        "an unmoved step out of time must be repeated"
    );
    let moved = StepAcknowledgement {
        outcome: StepOutcome {
            disposition: StepDisposition::Moved,
            ..StepOutcome::rejected()
        },
        duration: Duration::from_millis(400),
        reward_receipt: None,
    };
    let kept = super::detect_parked_command(async { step_at_deadline(Some(moved)) }).await;
    assert!(
        kept.is_ok_and(
            |(outcome, duration)| outcome.disposition == StepDisposition::Moved
                && duration == Some(Duration::from_millis(400))
        ),
        "a committed step must never repeat"
    );
}

#[cfg(test)]
#[tokio::test(start_paused = true)]
async fn the_first_overtaken_read_repeats_at_once_and_later_ones_back_off() {
    let retry = AdmissionRetryBudget::for_command_with_optional_root(None);
    let started = tokio::time::Instant::now();
    let mut overtaken = false;
    assert!(repeats_overtaken_read(&retry, &mut overtaken).await);
    assert_eq!(started.elapsed(), Duration::ZERO, "nothing to wait for");
    assert!(repeats_overtaken_read(&retry, &mut overtaken).await);
    assert_eq!(started.elapsed(), retry.backoff);
    // The window of the step still ends it, the first repeat included.
    while repeats_overtaken_read(&retry, &mut overtaken).await {}
    assert!(started.elapsed() <= super::COMMAND_HOLDER_WINDOW);
    tokio::time::sleep(super::COMMAND_HOLDER_WINDOW).await;
    assert!(!repeats_overtaken_read(&retry, &mut false).await);
}
