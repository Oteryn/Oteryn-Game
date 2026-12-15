//! Dynamic objects exposed when the eastern Citadel chamber collapses.
use crate::gameplay_transport::quest_callbacks::tile;
use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::shards_laboratory;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, Trigger};

struct Source {
    key: &'static str,
    position: Position,
    appearance: u16,
}
const SOURCES: [Source; 3] = [
    Source {
        key: "oteryn:quest-callback/authored-shards/magnolia-torch",
        position: Position {
            x: 33934,
            y: 32757,
            floor: -9,
        },
        appearance: 216,
    },
    Source {
        key: "oteryn:quest-callback/authored-shards/magnolia-icicles",
        position: Position {
            x: 33925,
            y: 32758,
            floor: -9,
        },
        appearance: 6966,
    },
    Source {
        key: shards_laboratory::MAGNOLIA_ROPE,
        position: shards_laboratory::MAGNOLIA_SHAFT,
        appearance: shards_laboratory::MAGNOLIA_SHAFT_APPEARANCE,
    },
];

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    position: Position,
    appearance: u16,
) -> bool {
    callback.trigger == Trigger::Use
        && callback.quest == "oteryn:quest.authored.shards_of_a_broken_moon_quest"
        && SOURCES.iter().any(|source| {
            source.key == callback.key
                && source.position == position
                && source.appearance == appearance
        })
}

pub(super) fn sync(map: &BundleMap, visible: bool) {
    for source in &SOURCES {
        map.facts
            .project_light_period_item(tile(source.position), source.appearance, visible, 0);
    }
}
