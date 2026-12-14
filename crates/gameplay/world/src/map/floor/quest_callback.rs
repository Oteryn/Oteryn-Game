//! Callback relocation uses the same sealed movement commit as stairs and rope.
use super::*;

enum LandingOccupancy {
    Exclusive,
    PlayersMayStack,
    Ignore,
}

struct CallbackTeleport<'a> {
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
    facing: Option<MovementFacing>,
    occupancy: LandingOccupancy,
    forced: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_quest_callback_teleport<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
) -> Result<impl crate::foundation::SourceStepCommitProof + 'a, MovementError> {
    prepare_quest_callback_teleport_facing(
        runtime,
        cells,
        actor,
        session,
        expected,
        destination,
        pz_blocked,
        closed,
        None,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "the proof binds the current actor, movement scope, landing rules and facing"
)]
pub fn prepare_quest_callback_teleport_facing<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
    facing: Option<MovementFacing>,
) -> Result<impl crate::foundation::SourceStepCommitProof + 'a, MovementError> {
    let proof = CallbackTeleport {
        cells,
        actor,
        session,
        expected,
        destination,
        pz_blocked,
        closed,
        facing,
        occupancy: LandingOccupancy::Exclusive,
        forced: false,
    };
    proof.check(runtime)?;
    Ok(proof)
}

/// A blocked-source rollback returns the actor to the square it stepped from. Crystal
/// teleports it back with `FLAG_NOLIMIT` (game.cpp `internalTeleport`), so neither another
/// creature nor protection-zone state on that square can strand the actor on the source.
#[allow(
    clippy::too_many_arguments,
    reason = "the proof binds the current actor, movement scope, origin and its facing"
)]
pub fn prepare_quest_step_return<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    origin: MovementLocalPosition,
    closed: &'a dyn CellBlocker,
    facing: Option<MovementFacing>,
) -> Result<impl crate::foundation::SourceStepCommitProof + 'a, MovementError> {
    let proof = CallbackTeleport {
        cells,
        actor,
        session,
        expected,
        destination: origin,
        pz_blocked: false,
        closed,
        facing,
        occupancy: LandingOccupancy::Ignore,
        forced: false,
    };
    proof.check(runtime)?;
    Ok(proof)
}

/// Source levers can send several eligible players to the same arrival square.
#[allow(
    clippy::too_many_arguments,
    reason = "binds the existing movement proof and source arrival policy"
)]
pub fn prepare_quest_encounter_member<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
    player_stack: bool,
) -> Result<impl crate::foundation::SourceStepCommitProof + 'a, MovementError> {
    let proof = CallbackTeleport {
        cells,
        actor,
        session,
        expected,
        destination,
        closed,
        pz_blocked,
        facing: None,
        occupancy: if player_stack {
            LandingOccupancy::PlayersMayStack
        } else {
            LandingOccupancy::Exclusive
        },
        forced: false,
    };
    proof.check(runtime)?;
    Ok(proof)
}

/// Forced source encounter exits may gather players on one landing tile.
/// Current map, actor/session and creature occupancy remain authoritative.
pub fn prepare_quest_encounter_ejection<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    closed: &'a dyn CellBlocker,
) -> Result<impl crate::foundation::SourceStepCommitProof + 'a, MovementError> {
    let proof = CallbackTeleport {
        cells,
        actor,
        session,
        expected,
        destination,
        closed,
        pz_blocked: false,
        facing: None,
        occupancy: LandingOccupancy::PlayersMayStack,
        forced: true,
    };
    proof.check(runtime)?;
    Ok(proof)
}

/// Source StepIn refusal can land on an occupied square with normal player control.
#[allow(
    clippy::too_many_arguments,
    reason = "binds the movement proof, source landing and protection zone policy"
)]
pub fn prepare_quest_step_refusal<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
) -> Result<impl crate::foundation::SourceStepCommitProof + 'a, MovementError> {
    let proof = CallbackTeleport {
        cells,
        actor,
        session,
        expected,
        destination,
        pz_blocked,
        closed,
        facing: None,
        occupancy: LandingOccupancy::Ignore,
        forced: false,
    };
    proof.check(runtime)?;
    Ok(proof)
}

impl CallbackTeleport<'_> {
    fn check(&self, runtime: &ChannelRuntimeV1) -> Result<(), MovementError> {
        // Only a forced encounter ejection moves a control-lost player.
        qualify_origin_control(
            runtime,
            self.cells,
            self.actor,
            self.session,
            self.expected,
            None,
            self.forced,
        )?;
        let to = self.destination;
        let cell = (to.x, to.y, i32::from(to.floor));
        if ground_of(self.cells)(cell) != Ground::Walkable
            || !landable_of(self.cells, self.pz_blocked, self.closed)(cell)
            || match self.occupancy {
                LandingOccupancy::Exclusive => runtime
                    .position_occupied_by_other(self.actor, to)
                    .map_err(MovementError::Actor)?,
                LandingOccupancy::PlayersMayStack => runtime
                    .positioned_melee_census()
                    .map_err(MovementError::Actor)?
                    .iter()
                    .any(|(actor, position, session)| {
                        *actor != self.actor && session.is_none() && position.position() == to
                    }),
                LandingOccupancy::Ignore => false,
            }
        {
            return Err(MovementError::Blocked);
        }
        Ok(())
    }
}

impl crate::foundation::source_step_seal::Sealed for CallbackTeleport<'_> {}
impl crate::foundation::SourceStepCommitProof for CallbackTeleport<'_> {
    fn validate_current(&self, runtime: &ChannelRuntimeV1) -> Result<(), CarrierError> {
        self.check(runtime).map_err(|_| CarrierError::PlanConflict)
    }
    fn parts(
        &self,
    ) -> (
        ExactActorRef,
        MovementPositionSnapshot,
        MovementLocalPosition,
        MovementFacing,
    ) {
        (
            self.actor,
            self.expected,
            self.destination,
            self.facing
                .or(self.expected.facing())
                .unwrap_or(MovementFacing::South),
        )
    }
}
