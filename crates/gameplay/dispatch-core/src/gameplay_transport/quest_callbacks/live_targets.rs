//! Core part of `gameplay_transport::quest_callbacks::live_targets`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::MapFacts;
use super::*;
use oteryn_gameplay_quests::quest::live_targets::LiveTarget;

pub fn place(at: TilePos) -> Position {
    Position {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

/// A row for the rest belongs to no object until `use_unmatched_tool` has put it on one.
pub fn matches(map: &BundleMap, callback: &Callback, row: &LiveTarget, key: u64) -> bool {
    let Some((at, _)) = crate::map::view::placement_of(key) else {
        return false;
    };
    if map.facts.base_hidden(key) {
        return false;
    }
    if row.takes_the_rest() {
        return callback.selector.position == Some(place(at));
    }
    current_form(map, key).is_some_and(|shown| row.takes(shown))
}
