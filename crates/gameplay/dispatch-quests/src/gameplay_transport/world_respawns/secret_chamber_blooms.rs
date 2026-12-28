//! Within the Tides, Secret Chambers. Project the source flowers on the
//! shared clock and keep the live Added placement as the map USE target.

use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::secret_chamber_blooms::BLOOMS;

/// The current guide describes momentary blooms without a fixed duration.
/// Show each transient blossom for two seconds per eight-second cycle.
pub fn sync(map: &BundleMap, utc_ms: Option<u64>) -> Option<u64> {
    let now = utc_ms?;
    let offset = now % BLOOM_CYCLE.bloom_cycle_ms;
    let visible = offset < BLOOM_CYCLE.bloom_visible_ms;
    let mut fleeting_on_map = false;
    for bloom in BLOOMS.iter() {
        let pos = tile(bloom.pos);
        if map.overlay.base().tile(pos.x, pos.y, pos.floor).is_none() {
            continue;
        }
        fleeting_on_map |= bloom.fleeting;
        map.facts
            .project_light_period_item(pos, bloom.appearance, !bloom.fleeting || visible, 0);
    }
    fleeting_on_map.then_some(if visible {
        BLOOM_CYCLE.bloom_visible_ms - offset
    } else {
        BLOOM_CYCLE.bloom_cycle_ms - offset
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BloomCycle {
    pub bloom_cycle_ms: u64,
    pub bloom_visible_ms: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static BLOOM_CYCLE: std::sync::LazyLock<BloomCycle> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/secret-chamber-cycle.json"
    ))
    .expect("invalid secret-chamber-cycle content")
});

#[test]
pub fn loads_bloom_cycle() {
    assert!(BLOOM_CYCLE.bloom_visible_ms < BLOOM_CYCLE.bloom_cycle_ms);
}
