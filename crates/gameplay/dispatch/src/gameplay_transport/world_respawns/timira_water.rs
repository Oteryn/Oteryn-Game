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

const PERIOD_MS: u64 = 8_000;
const VISIBLE_MS: u64 = 2_000;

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
    if at.floor != -10
        || !(33777..=33801).contains(&at.x)
        || !(32673..=32700).contains(&at.y)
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
        ShoreUse::Empty => appearance != 39269,
    }))
}

pub(in crate::gameplay_transport) fn shore_available(map: &BundleMap, callback: &Callback) -> bool {
    use crate::map::view::{EntrySource, MapFacts};
    let Some(ShoreUse::Fill { sparkling }) = shore_use(callback) else {
        return true;
    };
    let (x, y) = WATER[0];
    let marker = crate::map::overlay::TilePos { x, y, floor: -10 };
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
        x: 33793,
        y: 32679,
        floor: -10,
    };
    map.overlay
        .base()
        .tile(existing.x, existing.y, existing.floor)?;
    let offset = now % PERIOD_MS;
    let with_player = runtime.positioned_melee_census().is_ok_and(|census| {
        census.into_iter().any(|(_, cell, session)| {
            let at = cell.position();
            session.is_some()
                && at.floor == 10
                && (33777..=33801).contains(&at.x)
                && (32673..=32700).contains(&at.y)
        })
    });
    let sparkling = with_player && offset < VISIBLE_MS;
    for (x, y) in WATER {
        let at = crate::map::overlay::TilePos { x, y, floor: -10 };
        // Alternate the two original sprite forms deterministically across cells and cycles.
        let first = ((now / PERIOD_MS + u64::from(x) + u64::from(y)) & 1) == 0;
        map.facts
            .project_light_period_item(at, FIRST_SPARKLE, sparkling && first, 0);
        map.facts
            .project_light_period_item(at, SECOND_SPARKLE, sparkling && !first, 0);
    }
    let wait = if offset < VISIBLE_MS {
        VISIBLE_MS - offset
    } else {
        PERIOD_MS - offset
    };
    Some(wait)
}
