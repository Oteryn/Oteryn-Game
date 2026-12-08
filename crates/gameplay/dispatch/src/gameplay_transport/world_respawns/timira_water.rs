//! Timira's shallow water periodically projects one of two source sparkles.
use crate::foundation::ChannelRuntimeV1;
use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, ItemOnTarget, Trigger};
use oteryn_gameplay_quests::quest::world_callbacks::timira_water::{FIRST_SPARKLE, SECOND_SPARKLE, WATER};
pub(in crate::gameplay_transport) use oteryn_gameplay_quests::quest::world_callbacks::timira_water::{is_sparkle_callback, matches_source};

const QUEST: &str = "oteryn:quest.within_the_tides_quest";
const PREFIX: &str = "oteryn:quest-callback/authored-within-the-tides/";
const PERIOD_MS: u64 = 8_000;
const VISIBLE_MS: u64 = 2_000;
// Crystal actions_boss_timira_fight.lua:88–94, 298–338. The other
// retained cells in WATER project whichever sparkle is currently present.
const SHORE: [(u16, u16, u16); 13] = [
    (33792, 32677, 38136),
    (33792, 32678, 38126),
    (33792, 32679, 38126),
    (33792, 32680, 38126),
    (33792, 32681, 38134),
    (33793, 32681, 38130),
    (33793, 32682, 38126),
    (33793, 32683, 38134),
    (33794, 32683, 38130),
    (33794, 32684, 38134),
    (33795, 32684, 38125),
    (33796, 32684, 38125),
    (33797, 32684, 38125),
];

enum ShoreUse {
    Fill { sparkling: bool },
    Empty,
}

pub(in crate::gameplay_transport) fn is_shore_callback(callback: &Callback) -> bool {
    shore_use(callback).is_some()
}

pub(in crate::gameplay_transport) fn is_dump_tool(tool: &ItemOnTarget) -> bool {
    tool.item == "oteryn:item.tibia.i39243"
        && tool.selected_instance
        && tool.replacement.as_deref() == Some("oteryn:item.tibia.i39242")
}

fn shore_use(callback: &Callback) -> Option<ShoreUse> {
    let name = callback
        .key
        .strip_prefix(PREFIX)?
        .strip_prefix("timira-shore-")?;
    let source = callback.selector.native.as_ref()?;
    let tool = callback.item_on_target.as_ref()?;
    let at = source.position;
    if callback.quest != QUEST
        || callback.trigger != Trigger::Use
        || callback.selector.position != Some(at)
        || source.ordinal != 1
        || at.floor != -10
        || !SHORE.contains(&(at.x, at.y, source.appearance))
        || !tool.selected_instance
    {
        return None;
    }
    match (name, tool.item.as_str(), tool.replacement.as_deref()) {
        ("sparkles", "oteryn:item.tibia.i39242", Some("oteryn:item.tibia.i39244")) => {
            Some(ShoreUse::Fill { sparkling: true })
        }
        ("dirty", "oteryn:item.tibia.i39242", Some("oteryn:item.tibia.i39243")) => {
            Some(ShoreUse::Fill { sparkling: false })
        }
        ("empty", "oteryn:item.tibia.i39243", Some("oteryn:item.tibia.i39242")) => {
            Some(ShoreUse::Empty)
        }
        _ => None,
    }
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

pub(in crate::gameplay_transport) fn accepts_tool(callback: &Callback) -> bool {
    is_shore_callback(callback)
        || callback.item_on_target.as_ref().is_some_and(|tool| {
            tool.selected_instance
                && ((tool.item == "oteryn:item.tibia.i39242" && is_sparkle_callback(callback))
                    || (tool.item == "oteryn:item.tibia.i39244"
                        && matches!(
                            callback.key.strip_prefix(PREFIX),
                            Some("timira-shattered-water" | "timira-shattered-water-open")
                        )
                        && callback.quest == QUEST))
        })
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
