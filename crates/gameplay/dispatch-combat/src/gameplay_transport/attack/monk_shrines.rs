//! Read bonuses from the admitted quest copy under the Channel owner lock.

use crate::foundation::GameSessionId;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_admission::QuestSession;
use std::collections::HashMap;
use std::sync::Mutex;

pub type QuestSessions = Mutex<HashMap<GameSessionId, QuestSession>>;

pub fn counts(sessions: &QuestSessions, session: GameSessionId) -> (u8, u8) {
    let Ok(sessions) = sessions.lock() else {
        return (0, 0);
    };
    let Some(copy) = sessions.get(&session).and_then(|s| s.copy.as_ref()) else {
        return (0, 0);
    };
    let tracks = copy.tracks();
    (
        oteryn_gameplay_quests::quest::monk_shrines::completed_count(tracks) as u8,
        oteryn_gameplay_quests::quest::monk_shrines::offensive_count(tracks),
    )
}

pub fn is_monk(vocation: crate::spell::Vocation) -> bool {
    matches!(
        vocation,
        crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
    )
}

pub fn taken(
    sessions: &QuestSessions,
    session: GameSessionId,
    vocation: crate::spell::Vocation,
    damage: i64,
) -> Option<i64> {
    if !is_monk(vocation) {
        return Some(damage);
    }
    oteryn_gameplay_combat_rules::monk_shrines::MonkShrineBonuses::checked_in()?.taken(
        damage,
        counts(sessions, session).0,
        is_monk(vocation),
    )
}
