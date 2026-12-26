//! Core part of `gameplay_transport::quest_callbacks::encounter`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod escape_sources;
pub mod thalassara_access;

use super::*;

pub fn room_contains(
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    at: MovementLocalPosition,
) -> bool {
    encounter
        .areas()
        .any(|[min, max]| bounds_contain(min, max, at))
}

pub fn bounds_contain(
    min: oteryn_gameplay_quests::quest::world_callbacks::Position,
    max: oteryn_gameplay_quests::quest::world_callbacks::Position,
    at: MovementLocalPosition,
) -> bool {
    at.floor == -i16::from(min.floor)
        && (i32::from(min.x)..=i32::from(max.x)).contains(&at.x)
        && (i32::from(min.y)..=i32::from(max.y)).contains(&at.y)
}
