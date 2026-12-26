//! Core part of `gameplay_transport::quest_callbacks::dreamer_puzzles`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::MapFacts;
use super::*;

pub(super) fn matches_source(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
    appearance: u16,
) -> bool {
    let (unique, action) = if callback.key == "oteryn:quest-callback/m07/dreamer-riddle-exit" {
        (Some(50147), None)
    } else if callback
        .key
        .starts_with("oteryn:quest-callback/m07/dreamer-riddle-row-")
    {
        (None, Some(2245))
    } else if callback
        .key
        .starts_with("oteryn:quest-callback/m07/dreamer-riddle-column-")
    {
        (None, Some(2246))
    } else {
        return false;
    };
    callback.effects.ground_scene.is_some()
        && !map.facts.base_hidden(key)
        && map
            .facts
            .quest_callback_matches(key, unique, action, Some(appearance))
}
