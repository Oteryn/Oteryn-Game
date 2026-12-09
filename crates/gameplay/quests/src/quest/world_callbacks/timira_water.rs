//! The two projected Timira sparkle forms share the exact water cells.
use super::{Callback, ItemOnTarget, Position, Trigger};

const QUEST: &str = "oteryn:quest.within_the_tides_quest";
const PREFIX: &str = "oteryn:quest-callback/authored-within-the-tides/";

pub const FIRST_SPARKLE: u16 = 1722;
pub const SECOND_SPARKLE: u16 = 1723;
// Crystal actions_boss_timira_fight.lua:64–80 and 262–296.
pub const WATER: [(u16, u16); 15] = [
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

pub fn matches_source(callback: &Callback, at: Position, appearance: u16) -> bool {
    if callback.quest != QUEST
        || callback.trigger != Trigger::Use
        || !callback.item_on_target.as_ref().is_some_and(|tool| {
            tool.selected_instance
                && tool.count == 1
                && tool.item == "oteryn:item.tibia.i39242"
                && tool.replacement.as_deref() == Some("oteryn:item.tibia.i39244")
        })
        || at.floor != -10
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
    source.position == (Position { x, y, floor: -10 })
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

// Crystal actions_boss_timira_fight.lua:88–94, 298–338. The other
// retained cells in WATER project whichever sparkle is currently present.
pub const SHORE: [(u16, u16, u16); 13] = [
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

pub enum ShoreUse {
    Fill { sparkling: bool },
    Empty,
}

pub fn is_shore_callback(callback: &Callback) -> bool {
    shore_use(callback).is_some()
}

pub fn is_dump_tool(tool: &ItemOnTarget) -> bool {
    tool.item == "oteryn:item.tibia.i39243"
        && tool.selected_instance
        && tool.replacement.as_deref() == Some("oteryn:item.tibia.i39242")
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

pub fn accepts_tool(callback: &Callback) -> bool {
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
