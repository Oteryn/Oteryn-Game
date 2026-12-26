//! Timira's shallow water periodically projects one of two source sparkles.
use crate::foundation::ChannelRuntimeV1;
use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::timira_water::{FIRST_SPARKLE, SECOND_SPARKLE, ShoreUse, WATER, shore_use};
pub(in crate::gameplay_transport) use oteryn_gameplay_quests::quest::world_callbacks::timira_water::{is_dump_tool, is_shore_callback, is_sparkle_callback};
use oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::timira_water::SPARKLES;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::timira_water::WATER_ROOM;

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
