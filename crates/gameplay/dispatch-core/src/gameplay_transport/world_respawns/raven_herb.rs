//! Core part of `gameplay_transport::world_respawns::raven_herb`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

pub const BUSH: Position = Position {
    x: 33497,
    y: 32196,
    floor: -7,
};

pub const APPEARANCE: u16 = 25783;

const HARVEST: &str = "oteryn:quest-callback/qready1-threatened-raven-herb";

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    position: Position,
    appearance: u16,
) -> bool {
    callback.key == HARVEST && position == BUSH && appearance == APPEARANCE
}
