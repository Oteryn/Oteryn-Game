//! Child of the real player-vitals owner: one player step under the actual Channel owner
//! work-item lock, with its SPEED-1 step duration for the connection's pacing clock.

#[cfg(any(test, feature = "test-support"))]
use crate::content::NativeEntryMovementCells;
#[cfg(any(test, feature = "test-support"))]
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
#[cfg(any(test, feature = "test-support"))]
use crate::movement::CardinalStep;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::actor_movement::{
    StepInChannel, step_in_channel_with_source_step,
};

/// Equipment delta is supplied only by the actual persisted-equipment owner. An actor without
/// spell state keeps the established baseline Movement path. Every step is paced (SPEED-1
/// §4.3): its duration onto the destination is computed before the commit, and a step whose
/// duration cannot be computed is refused.
#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
#[cfg(any(test, feature = "test-support"))]
pub fn step_in_channel(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
    direction: CardinalStep,
    blocking: &dyn crate::map::floor::CellBlocker,
    equipment_delta: Option<i32>,
) -> StepInChannel {
    step_in_channel_with_source_step(
        runtime,
        states,
        cells,
        actor,
        session,
        now_us,
        direction,
        blocking,
        equipment_delta,
        None,
        &|| now_us,
    )
}
