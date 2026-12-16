//! Crystal event_raven_herb_bush.lua:1-28. The World clock owns one shared bush.
//! Collection still uses the existing personal, receipt-backed cooldown.

use super::super::quest_callbacks::tile;
use crate::map::boot::BundleMap;
use crate::world_clock::{DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, WorldClockSource, is_night};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

const BUSH: Position = Position {
    x: 33497,
    y: 32196,
    floor: -7,
};
const APPEARANCE: u16 = 25783;
const BIG_PLANTS: u16 = 51;
const HARVEST: &str = "oteryn:quest-callback/qready1-threatened-raven-herb";

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    position: Position,
    appearance: u16,
) -> bool {
    callback.key == HARVEST && position == BUSH && appearance == APPEARANCE
}

pub(super) fn sync(map: &BundleMap, utc_ms: Option<u64>) {
    let clock = WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS);
    let Some(minute) = utc_ms.and_then(|now| clock.tibian_minute(now)) else {
        return;
    };
    let pos = tile(BUSH);
    if map.overlay.base().tile(pos.x, pos.y, pos.floor).is_some() {
        map.facts
            .project_light_period_item(pos, APPEARANCE, is_night(minute), BIG_PLANTS);
    }
}
