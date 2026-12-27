//! Timira's shallow water periodically projects one of two source sparkles.
use crate::foundation::ChannelRuntimeV1;
use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::timira_water::{
    FIRST_SPARKLE, SECOND_SPARKLE, SHORE, ShoreUse, WATER, shore_use,
};
pub(in crate::gameplay_transport) use oteryn_gameplay_quests::quest::world_callbacks::timira_water::{
    is_dump_tool, is_shore_callback, is_sparkle_callback, matches_source,
};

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

pub(in crate::gameplay_transport) fn shore_available(map: &BundleMap, callback: &Callback) -> bool {
    use crate::map::view::{EntrySource, MapFacts};
    let Some(ShoreUse::Fill { sparkling }) = shore_use(callback) else {
        return true;
    };
    let (x, y) = WATER[0];
    let marker = crate::map::overlay::TilePos {
        x,
        y,
        floor: SPARKLES.existing.2,
    };
    let active = map.facts.movement_items(marker).into_iter().any(|entry| {
        matches!(entry.source, EntrySource::Added(id) if
            oteryn_gameplay_items::event_planting::world_change_item_source(id.get())
                == Some((entry.facts.appearance_id, x, y, 10)))
            && entry.facts.bound
            && !entry.facts.pickupable
            && matches!(entry.facts.appearance_id, FIRST_SPARKLE | SECOND_SPARKLE)
    });
    active == sparkling
}

pub(in crate::gameplay_transport) fn sync(
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    utc_ms: Option<u64>,
) -> Option<u64> {
    let now = utc_ms?;
    let existing = crate::map::overlay::TilePos {
        x: SPARKLES.existing.0,
        y: SPARKLES.existing.1,
        floor: SPARKLES.existing.2,
    };
    map.overlay
        .base()
        .tile(existing.x, existing.y, existing.floor)?;
    let offset = now % SPARKLES.period_ms;
    let with_player = runtime
        .positioned_melee_player_census()
        .is_ok_and(|census| {
            census.into_iter().any(|(_, cell, _)| {
                let at = cell.position();
                at.floor == -i16::from(SPARKLES.existing.2)
                    && (i32::from(WATER_ROOM.x.0)..=i32::from(WATER_ROOM.x.1)).contains(&at.x)
                    && (i32::from(WATER_ROOM.y.0)..=i32::from(WATER_ROOM.y.1)).contains(&at.y)
            })
        });
    let sparkling = with_player && offset < SPARKLES.visible_ms;
    for (x, y) in WATER {
        let at = crate::map::overlay::TilePos {
            x,
            y,
            floor: SPARKLES.existing.2,
        };
        // Alternate the two original sprite forms deterministically across cells and cycles.
        let first = ((now / SPARKLES.period_ms + u64::from(x) + u64::from(y)) & 1) == 0;
        map.facts
            .project_light_period_item(at, FIRST_SPARKLE, sparkling && first, 0);
        map.facts
            .project_light_period_item(at, SECOND_SPARKLE, sparkling && !first, 0);
    }
    let wait = if offset < SPARKLES.visible_ms {
        SPARKLES.visible_ms - offset
    } else {
        SPARKLES.period_ms - offset
    };
    Some(wait)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Sparkles {
    period_ms: u64,
    visible_ms: u64,
    existing: (u16, u16, i8),
    empty: u16,
}

/// The water room of the bonus trial. Its own reader checks the other fields of this file.
#[derive(serde::Deserialize)]
struct WaterRoom {
    #[serde(rename = "water_x")]
    x: (u16, u16),
    #[serde(rename = "water_y")]
    y: (u16, u16),
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static WATER_ROOM: std::sync::LazyLock<WaterRoom> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-bonus.json"
    ))
    .expect("invalid timira-bonus water room")
});
#[test]
fn embedded_water_room_loads() {
    std::sync::LazyLock::force(&WATER_ROOM);
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static SPARKLES: std::sync::LazyLock<Sparkles> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-sparkles.json"
    ))
    .expect("invalid timira-sparkles content")
});

#[test]
fn loads_sparkles() {
    assert!(SPARKLES.visible_ms < SPARKLES.period_ms);
}
