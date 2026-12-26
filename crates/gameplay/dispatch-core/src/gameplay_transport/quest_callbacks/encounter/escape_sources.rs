//! Core part of `gameplay_transport::quest_callbacks::encounter::escape_sources`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_quests::quest::shards_laboratory;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::world_callbacks::Trigger;

pub struct Source {
    key: &'static str,
    pub position: Position,
    pub appearance: u16,
}

pub const SOURCES: [Source; 3] = [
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
