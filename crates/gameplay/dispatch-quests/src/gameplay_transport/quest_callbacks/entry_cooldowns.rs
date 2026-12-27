//! The lever of a native fight writes the cooldown of its boss for the whole party, with the paid
//! entry of `court_warlock`.

use crate::durability::boss_encounter::{SourceBossLever, SourceRoom};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::court_warlock::{SourceBossMember, time_in_words};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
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

/// Crystal data/libs/functions/boss_lever.lua:196-209: what the waiting player reads and what the
/// player at the lever reads about another one.
pub fn wait_words(name: &str, left: u64) -> (String, String) {
    let rest = format!("{} to face {name} again!", time_in_words(left));
    (
        format!("You have to wait {rest}"),
        format!("A member in your team has to wait {rest}"),
    )
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Tells a refused party who has to wait and how long. Another reason for the refusal, and a
    /// time that could not be read, stay without words.
    pub async fn tell_entry_waits(
        &self,
        map: &BundleMap,
        lever: SourceBossLever,
        session: GameSessionId,
        members: &[SourceBossMember],
        party: &[CurrentCharacterItemFence],
    ) {
        let Some(row) = source::of_boss(lever.boss()) else {
            return;
        };
        for (&(_, position, member, _), fence) in members.iter().zip(party) {
            let left = self
                .root
                .read_boss_cooldown_left(self.character, self.holder, *fence, row.boss_key)
                .await;
            let Ok(Some(left @ 1..)) = left else {
                continue;
            };
            let (own, about) = wait_words(row.name, left);
            self.states.chat.push_quest_feedback(member, &own);
            if member != session {
                self.states.chat.push_quest_feedback(session, &about);
            }
            if let Some(at) = native(position.position()) {
                map.facts.emit_movement_effect(at, POFF);
            }
        }
    }
}
