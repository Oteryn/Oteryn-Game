//! Post-commit wolf projection under the existing Channel creature owner.
use super::*;
use oteryn_gameplay_world_change::phase;

pub(super) fn attempt(
    position: crate::map::overlay::TilePos,
    material: u16,
    appearance: u16,
) -> Option<oteryn_gameplay_items::fishing::GatheringAttempt> {
    phase::membership()?
        .station((position.x, position.y, -position.floor), appearance)
        .then_some(())?;
    Some(oteryn_gameplay_items::fishing::GatheringAttempt {
        after: (appearance == phase::BOG).then_some(appearance),
        yield_item: Some(phase::station_output(phase::BURNING, material, appearance)?),
        consumes_bait: true,
    })
}
