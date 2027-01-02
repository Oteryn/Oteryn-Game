//! Crystal 201189f court_warlock_fight.lua:26-40,363-414.
//! Numeric timings are explicitly unconfirmed in the donor; retain them verbatim.
use super::{Callback, Position};

crate::quest::const_profile::profile! { "court-warlock.json";
    pub KEY: &'static str = key: text,
    pub QUEST: &'static str = quest: text,
    pub TRACK: &'static str = track: text,
    pub BOSS: &'static str = boss: text,
    pub EXIT: Position = exit: position,
}

pub fn callback() -> Result<Callback, String> {
    super::witness::COURT
        .get(KEY)
        .filter(|row| row.quest == QUEST)
        .cloned()
        .ok_or_else(|| "invalid court warlock lever".into())
}

pub(super) fn exact(candidate: &Callback) -> bool {
    candidate.key == KEY && callback().is_ok_and(|canonical| candidate == &canonical)
}
