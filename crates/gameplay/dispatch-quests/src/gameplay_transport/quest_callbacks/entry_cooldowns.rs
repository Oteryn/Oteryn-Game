//! The lever of a native fight writes the cooldown of its boss for the whole party, with the paid
//! entry of `court_warlock`.

use crate::durability::boss_encounter::{SourceBossLever, SourceRoom};
use oteryn_gameplay_quests::quest::entry_cooldowns as source;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

pub const POFF: u16 = 3;

pub fn lever(callback: &Callback) -> Option<SourceBossLever> {
    lever_of(source::of(&callback.key)?, callback)
}

pub fn lever_of(row: &source::EntryCooldown, callback: &Callback) -> Option<SourceBossLever> {
    let players = callback.effects.encounter.as_ref()?.players.len();
    Some(SourceBossLever::Room(SourceRoom {
        boss: row.boss_key,
        creature: row.boss,
        cooldown_s: row.cooldown_s,
        replaces: false,
        at_kill: false,
        max_party: u8::try_from(players).ok()?,
        gate: None,
    }))
}
