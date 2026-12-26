//! Core part of `gameplay_transport::paced_movement`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::HolderBusy;
pub use blocking::BlockedStepLog;
use std::sync::Mutex;
use std::sync::Weak;
pub mod blocking;
pub mod special_movement;
pub mod underwater_drown;

use super::actor_spell::ChannelSpellStates;
use super::connection::StepOutcome;
use super::world_spatial::StepDisposition;
use super::*;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementPositionSnapshot;
use std::time::Duration;

#[derive(Clone, Copy)]
pub enum MovementWitness {
    Follow(ExactActorRef, MovementPositionSnapshot),
    ForcedPush(ExactActorRef, MovementPositionSnapshot),
}

impl MovementWitness {
    pub fn is_current(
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

pub struct PlayerBundleDoors<'a> {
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

pub fn player_bundle_doors<'a>(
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

/// The answer of a step that moved nothing when its time ran out. It met a busy store, not an
/// obstacle: it is parked like a refused holder, so an autowalk repeats it instead of ending.
pub fn unmoved_step_at_deadline() -> (StepOutcome, Option<Duration>) {
    operator_event("event=step_rejected_operation_deadline");
    super::park_command(super::HolderBusy::deadline());
    (StepOutcome::rejected(), None)
}

pub fn movement_failure(error: crate::movement::MovementError) -> (StepOutcome, Option<Duration>) {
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

/// Why a pending STEP publication was not drained. Its phase stays pending either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepDrainError {
    /// A guarded phase met a busy holder; retry outside the lane through the FIFO.
    HolderBusy(crate::durability::HolderBusy),
    /// Another drain is active, or the step's owner state is unavailable.
    Unavailable,
}

#[derive(Default)]
pub struct StepPublications {
    pub pending: std::sync::Mutex<Vec<PendingStepPublication>>,
    pub active: std::sync::Mutex<Vec<(ExactActorRef, GameSessionId)>>,
    pub drain_finished: tokio::sync::Notify,
}

impl StepPublications {
    pub fn forget_session(&self, session: GameSessionId) {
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
    pub fn resume(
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

pub struct RewardStepReceipt {
    pub deadline: Option<tokio::time::Instant>,
    pub outcome: Mutex<Option<StepOutcome>>,
}

#[derive(Clone)]
pub struct PendingStepPublication {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub generation: u64,
    pub origin: Option<MovementPositionSnapshot>,
    pub translated: MovementPositionSnapshot,
    pub at: MovementPositionSnapshot,
    pub reward_receipt: Option<Weak<RewardStepReceipt>>,
    pub blocked_callback: Option<(usize, u64)>,
    pub kind: PublicationKind,
    /// The departed doorway as it read at the commit; its close acts on this identity only.
    pub doorway: Option<special_movement::DepartedDoorway>,
    pub now: u64,
    pub optional_pvp: Option<bool>,
    pub phase: StepCallback,
    /// The submitted Dawnport trial whose live install is still owed.
    pub trial: Option<Box<super::vocation_choice::RetainedNpcVocation>>,
}

#[derive(Clone, Copy)]
pub enum PublicationKind {
    Step(StepDirection),
    /// A USE's departed-door close deferred by a busy holder; it has no later phase.
    DepartedDoor,
}

/// The phases in drain order.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum StepCallback {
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

impl StepPublications {
    pub fn contains(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.pending.lock().is_ok_and(|pending| {
            pending
                .iter()
                .any(|step| step.actor == actor && step.session == session)
        })
    }

    /// Keep the trial about to commit on its STEP: a drain cancelled after the commit then
    /// resumes with the live install. `false` when the STEP is gone.
    pub fn retain_trial(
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
    pub fn parks_door_close(&self) -> bool {
        self.doorway.is_some_and(|doorway| doorway.has_door())
    }

    pub fn same_step(&self, other: &Self) -> bool {
        self.actor == other.actor
            && self.session == other.session
            && self.generation == other.generation
            && self.translated == other.translated
    }
}

impl channel_states::ChannelSessionStates {
    pub fn door_storage_met(&self, session: GameSessionId, action: u16) -> bool {
        self.quest_sessions.lock().ok().is_some_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|quest| quest.copy.as_ref())
                .is_some_and(|copy| copy.meets_door_storage(action))
        })
    }

    pub fn admits_door_requirement(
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

pub struct PlayerDoorAccess<'a> {
    pub inner: &'a dyn crate::map::floor::CellBlocker,
    pub level: Option<u32>,
    pub states: &'a super::channel_states::ChannelSessionStates,
    pub session: GameSessionId,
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
