//! The two projected Timira sparkle forms share the exact water cells.
use super::{Callback, Position, Trigger};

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
