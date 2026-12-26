//! Within the Tides, Secret Chambers. Project the source flowers on the
//! shared clock and keep the live Added placement as the map USE target.
use super::super::quest_callbacks::tile;
use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

struct Bloom {
    callback: &'static str,
    pos: Position,
    appearance: u16,
    fleeting: bool,
}

const BLOOMS: [Bloom; 3] = [
    Bloom {
        callback: "oteryn:quest-callback/authored-within-the-tides/dawnfire-blossoms",
        pos: Position {
            x: 33279,
            y: 32785,
            floor: -7,
        },
        appearance: 38644,
        fleeting: true,
    },
    Bloom {
        callback: "oteryn:quest-callback/authored-within-the-tides/frost-flowers",
        pos: Position {
            x: 32082,
            y: 31527,
            floor: -7,
        },
        appearance: 38648,
        fleeting: true,
    },
    Bloom {
        callback: "oteryn:quest-callback/authored-within-the-tides/midnight-flowers",
        pos: Position {
            x: 33262,
            y: 31735,
            floor: -10,
        },
        appearance: 38850,
        fleeting: false,
    },
];

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    position: Position,
    appearance: u16,
) -> bool {
    BLOOMS.iter().any(|bloom| {
        bloom.callback == callback.key && bloom.pos == position && bloom.appearance == appearance
    })
}

/// The current guide describes momentary blooms without a fixed duration.
/// Show each transient blossom for two seconds per eight-second cycle.
pub(in crate::gameplay_transport) fn sync(map: &BundleMap, utc_ms: Option<u64>) -> Option<u64> {
    let now = utc_ms?;
    let offset = now % BLOOM_CYCLE.bloom_cycle_ms;
    let visible = offset < BLOOM_CYCLE.bloom_visible_ms;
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
        BLOOM_CYCLE.bloom_visible_ms - offset
    } else {
        BLOOM_CYCLE.bloom_cycle_ms - offset
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BloomCycle {
    bloom_cycle_ms: u64,
    bloom_visible_ms: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static BLOOM_CYCLE: std::sync::LazyLock<BloomCycle> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/secret-chamber-cycle.json"
    ))
    .expect("invalid secret-chamber-cycle content")
});

#[test]
fn loads_bloom_cycle() {
    assert!(BLOOM_CYCLE.bloom_visible_ms < BLOOM_CYCLE.bloom_cycle_ms);
}
