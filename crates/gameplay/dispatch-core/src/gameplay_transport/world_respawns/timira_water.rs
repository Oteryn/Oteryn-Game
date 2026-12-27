//! Core part of `gameplay_transport::world_respawns::timira_water`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::timira_water::SHORE;
use oteryn_gameplay_quests::quest::world_callbacks::timira_water::ShoreUse;
pub use oteryn_gameplay_quests::quest::world_callbacks::timira_water::matches_source;
use oteryn_gameplay_quests::quest::world_callbacks::timira_water::shore_use;

/// The water room of the bonus trial. Its own reader checks the other fields of this file.
#[derive(serde::Deserialize)]
pub struct WaterRoom {
    #[serde(rename = "water_x")]
    pub x: (u16, u16),
    #[serde(rename = "water_y")]
    pub y: (u16, u16),
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static WATER_ROOM: std::sync::LazyLock<WaterRoom> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-bonus.json"
    ))
    .expect("invalid timira-bonus water room")
});
#[test]
fn embedded_water_room_loads() {
    std::sync::LazyLock::force(&WATER_ROOM);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sparkles {
    pub period_ms: u64,
    pub visible_ms: u64,
    pub existing: (u16, u16, i8),
    pub empty: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static SPARKLES: std::sync::LazyLock<Sparkles> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-sparkles.json"
    ))
    .expect("invalid timira-sparkles content")
});

#[test]
fn loads_sparkles() {
    assert!(SPARKLES.visible_ms < SPARKLES.period_ms);
}

pub(in crate::gameplay_transport) fn matches_shore(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
) -> Option<bool> {
    use crate::map::view::MapFacts;
    let action = shore_use(callback)?;
    let Some((at, ordinal)) = crate::map::view::placement_of(key) else {
        return Some(false);
    };
    if at.floor != SPARKLES.existing.2
        || !(WATER_ROOM.x.0..=WATER_ROOM.x.1).contains(&at.x)
        || !(WATER_ROOM.y.0..=WATER_ROOM.y.1).contains(&at.y)
        || map.facts.base_hidden(key)
        || map.facts.house_tile(at)
    {
        return Some(false);
    }
    let appearance = map
        .overlay
        .base()
        .tile(at.x, at.y, at.floor)
        .and_then(|tile| {
            tile.ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))
        })
        .and_then(|(id, _)| map.facts.base_entry(at, ordinal, *id))
        .map(|facts| facts.appearance_id);
    Some(appearance.is_some_and(|appearance| match action {
        ShoreUse::Fill { .. } => ordinal == 1 && SHORE.contains(&(at.x, at.y, appearance)),
        ShoreUse::Empty => appearance != SPARKLES.empty,
    }))
}
