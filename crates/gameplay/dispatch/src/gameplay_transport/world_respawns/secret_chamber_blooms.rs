//! Within the Tides, Secret Chambers. Project the source flowers on the
//! shared clock and keep the live Added placement as the map USE target.
use super::super::quest_callbacks::tile;
use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

struct Bloom {
    callback: String,
    pos: Position,
    appearance: u16,
    fleeting: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SecretChamberBloomsContent {
    #[serde(rename = "source")]
    _source: &'static str,
    stages: [(&'static str, bool); 3],
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static FLOWERS: std::sync::LazyLock<SecretChamberBloomsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/secret-chamber-blooms.json"
    ))
    .expect("invalid secret chamber blooms content")
});
// Reuse the authored selectors. Only the display timing is local to this projection.
#[allow(clippy::expect_used)]
static BLOOMS: std::sync::LazyLock<[Bloom; 3]> = std::sync::LazyLock::new(|| {
    use oteryn_gameplay_quests::quest::authored_bindings::{Bindings, Trigger};
    let journey: Bindings = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-bindings/within_the_tides_journey.json"
    ))
    .expect("invalid journey");
    FLOWERS.stages.map(|(key, fleeting)| {
        let callback = journey
            .quests
            .iter()
            .flat_map(|q| &q.stages)
            .find_map(|stage| match &stage.trigger {
                Trigger::MapUse { callback } if stage.key == key => Some(callback),
                _ => None,
            })
            .expect("missing bloom stage");
        Bloom {
            callback: callback.key.clone(),
            pos: callback.selector.position.expect("bloom position"),
            appearance: callback.selector.appearance.expect("bloom appearance"),
            fleeting,
        }
    })
});
/// Parses the large embedded content of this module before the node serves.
pub(in crate::gameplay_transport) fn preload_content() {
    std::sync::LazyLock::force(&FLOWERS);
    std::sync::LazyLock::force(&BLOOMS);
}
#[test]
fn secret_chamber_blooms_content_invariants() {
    assert_eq!(FLOWERS.stages.len(), 3);
    assert!(FLOWERS.stages.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(BLOOMS.len(), 3);
}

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
