//! The two projected Timira sparkle forms share the exact water cells.
use super::{Callback, ItemOnTarget, Position, Trigger};

use super::timira_group::{PREFIX, QUEST};

// Crystal actions_boss_timira_fight.lua:64–80, 88–94, 262–296, 298–338.
// The retained cells in WATER project whichever sparkle is currently present.
crate::quest::const_profile::profile! { "timira-water.json";
    pub FIRST_SPARKLE: u16 = first_sparkle: word,
    pub SECOND_SPARKLE: u16 = second_sparkle: word,
    pub WATER: [(u16, u16); 15] = water: pair[15],
    pub SHORE: [(u16, u16, u16); 13] = shore: triple[13],
    FLOOR: i8 = floor: floor,
    BUCKET_COUNT: u16 = bucket_count: word,
    EMPTY_BUCKET: &'static str = empty_bucket: text,
    DIRTY_BUCKET: &'static str = dirty_bucket: text,
    SPARKLING_BUCKET: &'static str = sparkling_bucket: text,
}

pub fn matches_source(callback: &Callback, at: Position, appearance: u16) -> bool {
    if callback.quest != QUEST
        || callback.trigger != Trigger::Use
        || !callback.item_on_target.as_ref().is_some_and(|tool| {
            tool.selected_instance
                && tool.count == BUCKET_COUNT
                && tool.item == EMPTY_BUCKET
                && tool.replacement.as_deref() == Some(SPARKLING_BUCKET)
        })
        || at.floor != FLOOR
        || !WATER.contains(&(at.x, at.y))
        || !matches!(appearance, FIRST_SPARKLE | SECOND_SPARKLE)
    {
        return false;
    }
    let Some(source) = callback.selector.native.as_ref() else {
        return false;
    };
    let key = match appearance {
        FIRST_SPARKLE => "timira-sparkling-water-1722",
        SECOND_SPARKLE => "timira-sparkling-water-1723",
        _ => return false,
    };
    let (x, y) = WATER[0];
    source.position == (Position { x, y, floor: FLOOR })
        && callback.selector.position == Some(source.position)
        && source.ordinal == 0
        && source.appearance == appearance
        && callback.key.strip_prefix(PREFIX) == Some(key)
}

pub fn is_sparkle_callback(callback: &Callback) -> bool {
    callback
        .selector
        .native
        .as_ref()
        .is_some_and(|source| matches_source(callback, source.position, source.appearance))
}

pub enum ShoreUse {
    Fill { sparkling: bool },
    Empty,
}

pub fn is_shore_callback(callback: &Callback) -> bool {
    shore_use(callback).is_some()
}

pub fn is_dump_tool(tool: &ItemOnTarget) -> bool {
    tool.item == DIRTY_BUCKET
        && tool.selected_instance
        && tool.replacement.as_deref() == Some(EMPTY_BUCKET)
}

pub fn shore_use(callback: &Callback) -> Option<ShoreUse> {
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
        || at.floor != FLOOR
        || !SHORE.contains(&(at.x, at.y, source.appearance))
        || !tool.selected_instance
    {
        return None;
    }
    match (name, tool.item.as_str(), tool.replacement.as_deref()) {
        ("sparkles", EMPTY_BUCKET, Some(SPARKLING_BUCKET)) => {
            Some(ShoreUse::Fill { sparkling: true })
        }
        ("dirty", EMPTY_BUCKET, Some(DIRTY_BUCKET)) => Some(ShoreUse::Fill { sparkling: false }),
        ("empty", DIRTY_BUCKET, Some(EMPTY_BUCKET)) => Some(ShoreUse::Empty),
        _ => None,
    }
}

pub fn accepts_tool(callback: &Callback) -> bool {
    is_shore_callback(callback)
        || callback.item_on_target.as_ref().is_some_and(|tool| {
            tool.selected_instance
                && ((tool.item == EMPTY_BUCKET && is_sparkle_callback(callback))
                    || (tool.item == SPARKLING_BUCKET
                        && matches!(
                            callback.key.strip_prefix(PREFIX),
                            Some("timira-shattered-water" | "timira-shattered-water-open")
                        )
                        && callback.quest == QUEST))
        })
}
