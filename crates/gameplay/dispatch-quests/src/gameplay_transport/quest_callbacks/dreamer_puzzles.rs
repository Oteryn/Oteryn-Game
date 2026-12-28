//! Dreamer puzzle checks against the live World.

use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::dreamer_puzzles::RIDDLE_CONTROLS;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_quests::quest::dreamer_puzzles as puzzle;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

pub fn walls_open(map: &BundleMap, content: &[Callback]) -> bool {
    let callbacks: Vec<&Callback> = content
        .iter()
        .filter(|c| c.key.starts_with(RIDDLE_CONTROLS.lever))
        .collect();
    puzzle::WALL_CONTROLS.iter().all(|&(x, y)| {
        let pos = TilePos {
            x,
            y,
            floor: RIDDLE_CONTROLS.floor,
        };
        // The walls can return a second before their levers. Require the
        // actual source walls to be hidden independently of lever appearance.
        callbacks.iter().any(|lever| {
            lever.selector.position.is_some_and(|p| tile(p) == pos)
                && !lever.passages.is_empty()
                && lever.passages.iter().all(|passage| {
                    let at = tile(passage.position);
                    let Some(base) = map.overlay.base().tile(at.x, at.y, at.floor) else {
                        return false;
                    };
                    let mut walls = base
                        .ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .enumerate()
                        .filter_map(|(ordinal, (id, _))| {
                            let ordinal = u8::try_from(ordinal).ok()?;
                            (map.facts.quest_callback_base_appearance(at, ordinal, *id)?
                                == passage.appearance)
                                .then(|| placement_key(at, ordinal))
                                .flatten()
                        });
                    match walls.next() {
                        Some(key) => map.facts.base_hidden(key) && walls.next().is_none(),
                        None => passage.if_present,
                    }
                })
        })
    })
}
