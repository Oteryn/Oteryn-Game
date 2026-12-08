//! Timira's shallow water periodically projects one of two source sparkles.
use crate::foundation::ChannelRuntimeV1;
use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, Trigger};

const QUEST: &str = "oteryn:quest.within_the_tides_quest";
const PREFIX: &str = "oteryn:quest-callback/authored-within-the-tides/";
const PERIOD_MS: u64 = 8_000;
const VISIBLE_MS: u64 = 2_000;
const FIRST_SPARKLE: u16 = 1722;
const SECOND_SPARKLE: u16 = 1723;
// Crystal actions_boss_timira_fight.lua:64–80 and 262–296.
const WATER: [(u16, u16); 15] = [
    (33793, 32679),
    (33794, 32679),
    (33793, 32680),
    (33794, 32680),
    (33795, 32680),
    (33793, 32681),
    (33794, 32681),
    (33795, 32681),
    (33796, 32681),
    (33794, 32682),
    (33795, 32682),
    (33796, 32682),
    (33794, 32683),
    (33795, 32683),
    (33796, 32683),
];

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    at: Position,
    appearance: u16,
) -> bool {
    if callback.quest != QUEST
        || callback.trigger != Trigger::Use
        || at.floor != -10
        || !WATER.contains(&(at.x, at.y))
        || !matches!(appearance, FIRST_SPARKLE | SECOND_SPARKLE)
    {
        return false;
    }
    let cut = callback
        .key
        .strip_prefix(PREFIX)
        .and_then(|key| key.strip_prefix("timira-sparkling-water-"));
    cut.is_some_and(|suffix| {
        let mut parts = suffix.split('-');
        parts.next().and_then(|part| part.parse().ok()) == Some(at.x)
            && parts.next().and_then(|part| part.parse().ok()) == Some(at.y)
            && parts.next().and_then(|part| part.parse().ok()) == Some(appearance)
            && parts.next().is_none()
    })
}

pub(in crate::gameplay_transport) fn accepts_tool(callback: &Callback) -> bool {
    callback.item_on_target.as_ref().is_some_and(|tool| {
        tool.selected_instance
            && ((tool.item == "oteryn:item.tibia.i39242"
                && callback.selector.native.as_ref().is_some_and(|source| {
                    matches_source(callback, source.position, source.appearance)
                }))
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
