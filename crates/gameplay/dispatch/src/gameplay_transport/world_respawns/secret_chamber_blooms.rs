//! Within the Tides, Secret Chambers. Project the source flowers on the
//! shared clock and keep the live Added placement as the map USE target.
use super::super::quest_callbacks::tile;
use crate::map::boot::BundleMap;

use oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::secret_chamber_blooms::BLOOMS;

const BLOOM_CYCLE_MS: u64 = 8_000;
const BLOOM_VISIBLE_MS: u64 = 2_000;

/// The current guide describes momentary blooms without a fixed duration.
/// Show each transient blossom for two seconds per eight-second cycle.
pub(in crate::gameplay_transport) fn sync(map: &BundleMap, utc_ms: Option<u64>) -> Option<u64> {
    let now = utc_ms?;
    let offset = now % BLOOM_CYCLE_MS;
    let visible = offset < BLOOM_VISIBLE_MS;
    let mut fleeting_on_map = false;
    for bloom in BLOOMS {
        let pos = tile(bloom.pos);
        if map.overlay.base().tile(pos.x, pos.y, pos.floor).is_none() {
            continue;
        }
        fleeting_on_map |= bloom.fleeting;
        map.facts
            .project_light_period_item(pos, bloom.appearance, !bloom.fleeting || visible, 0);
    }
    fleeting_on_map.then_some(if visible {
        BLOOM_VISIBLE_MS - offset
    } else {
        BLOOM_CYCLE_MS - offset
    })
}
