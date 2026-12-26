//! Core part of `gameplay_transport::quest_callbacks::timira_bonus`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::timira_chest;
use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::APPEARANCE;

pub(super) fn matches_source(callback: &Callback, pos: TilePos, appearance: u16) -> bool {
    appearance == APPEARANCE
        && timira_chest::room(callback).is_some_and(|room| tile(room.position()) == pos)
}
