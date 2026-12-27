//! Crystal event_raven_herb_bush.lua:1-28. The World clock owns one shared bush.
//! Collection still uses the existing personal, receipt-backed cooldown.

use super::super::quest_callbacks::tile;
use crate::map::boot::BundleMap;
use crate::world_clock::{DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, WorldClockSource, is_night};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

fn bush() -> Position {
    let (x, y, floor) = RAVEN_HERB.bush;
    Position { x, y, floor }
}

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    position: Position,
    appearance: u16,
) -> bool {
    callback.key == RAVEN_HERB.harvest && position == bush() && appearance == RAVEN_HERB.appearance
}

pub(super) fn sync(map: &BundleMap, utc_ms: Option<u64>) {
    let clock = WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS);
    let Some(minute) = utc_ms.and_then(|now| clock.tibian_minute(now)) else {
        return;
    };
    let pos = tile(bush());
    if map.overlay.base().tile(pos.x, pos.y, pos.floor).is_some() {
        map.facts.project_light_period_item(
            pos,
            RAVEN_HERB.appearance,
            is_night(minute),
            RAVEN_HERB.big_plants,
        );
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RavenHerb<'a> {
    bush: (u16, u16, i8),
    appearance: u16,
    big_plants: u16,
    harvest: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static RAVEN_HERB: std::sync::LazyLock<RavenHerb<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/raven-herb-bush.json"
    ))
    .expect("invalid raven-herb-bush content")
});

#[test]
fn loads_raven_herb() {
    assert!(RAVEN_HERB.appearance > 0);
}
