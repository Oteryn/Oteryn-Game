//! A reward door reads the actual once-claim and commits through the native door book.

use crate::foundation::{
    ChannelRuntimeV1, MovementLocalPosition, MovementPositionSnapshot, SourceStepCommitProof,
};
use crate::map::door::DoorUse;
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, matches};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub fn commit_reward_door_step(
    runtime: &mut ChannelRuntimeV1,
    proof: impl SourceStepCommitProof,
    open: bool,
    toggle: impl FnOnce() -> Option<DoorUse>,
) -> Result<MovementPositionSnapshot, UseDisposition> {
    let mut toggle_result = None;
    runtime
        .commit_source_step_and_project(proof, || {
            toggle_result = toggle();
            matches!(toggle_result, Some(DoorUse::Toggled { open: actual, .. }) if actual == open)
        })
        .map_err(|_| match toggle_result {
            Some(DoorUse::Stale) => UseDisposition::StaleState,
            _ => UseDisposition::Rejected,
        })
}

pub fn destination_of(target: TilePos) -> MovementLocalPosition {
    local(Position {
        x: target.x,
        y: target.y,
        floor: target.floor,
    })
}
