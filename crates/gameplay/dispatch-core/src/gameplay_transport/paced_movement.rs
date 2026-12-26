//! Core part of `gameplay_transport::paced_movement`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::HolderBusy;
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
