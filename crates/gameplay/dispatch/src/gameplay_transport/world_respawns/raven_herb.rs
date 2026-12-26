//! Crystal event_raven_herb_bush.lua:1-28. The World clock owns one shared bush.
//! Collection still uses the existing personal, receipt-backed cooldown.

use super::super::quest_callbacks::tile;
use crate::map::boot::BundleMap;
use crate::world_clock::{DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, WorldClockSource, is_night};

use oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::raven_herb::{
    APPEARANCE, BUSH,
};

const BIG_PLANTS: u16 = 51;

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
