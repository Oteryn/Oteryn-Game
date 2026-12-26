//! Core part of `gameplay_transport::quest_callbacks::encounter::thalassara_access`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::map::view::MapFacts;

pub const PORTAL: &str = "oteryn:quest-callback/authored-make-believe/step-into-light-portal";

pub(in crate::gameplay_transport::quest_callbacks) const EXIT: &str =
    "oteryn:quest-callback/authored-make-believe/step-into-light-exit";

pub const OPEN_PORTAL: u16 = 37000;

pub const PORTAL_ORDINAL: u8 = 2;

pub const NORTH: TilePos = TilePos {
    x: 33998,
    y: 32620,
    floor: -8,
};

const RAW_EXIT: TilePos = TilePos {
    x: 33990,
    y: 32617,
    floor: -1,
};

/// Where the map itself sends the room's south portal; the quest exit replaces it.
const RAW_RETURN: TilePos = TilePos {
    x: 33990,
    y: 32623,
    floor: -1,
};

/// The caller has already bound `key` to the exit's authored tile and ordinal.
pub(in crate::gameplay_transport::quest_callbacks) fn matches_exit(
    map: &BundleMap,
    key: u64,
    appearance: u16,
) -> bool {
    map.facts
        .quest_callback_native_teleport(key, appearance, RAW_RETURN)
}

pub(in crate::gameplay_transport::quest_callbacks) fn matches_open_portal(
    map: &BundleMap,
    key: u64,
    id: u32,
) -> bool {
    placement_key(NORTH, PORTAL_ORDINAL) == Some(key)
        && map
            .facts
            .quest_callback_native_teleport(key, OPEN_PORTAL, RAW_EXIT)
        && map
            .facts
            .base_entry(NORTH, PORTAL_ORDINAL, id)
            .is_some_and(|entry| entry.appearance_id == OPEN_PORTAL)
}
