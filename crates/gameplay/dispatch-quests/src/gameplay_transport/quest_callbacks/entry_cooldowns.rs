//! The lever of a native fight writes the cooldown of its boss for the whole party, with the paid
//! entry of `court_warlock`.

use crate::content::ProjectV2AuthoringProfileData;
use crate::content::native_gameplay::NativeGameplayState;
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
        cooldown_s: if oteryn_gameplay_quests::quest::native_kills::charges_at_death(row.boss_key) {
            0
        } else {
            row.cooldown_s
        },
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

/// The name `BossLever` prints (boss_lever.lua:196-209): the display name of the boss creature.
fn creature_display_name<'a>(content: &'a NativeGameplayState, key: &str) -> Option<&'a str> {
    let row = content
        .creature_profiles()
        .records
        .iter()
        .find(|row| row.profile.target.key == key)?;
    let ProjectV2AuthoringProfileData::Creature(profile) = &row.profile.data else {
        return None;
    };
    Some(profile.details.as_deref()?.display_name.as_str())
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
        let (name, boss) = match source::of_boss(lever.boss()) {
            Some(row) => (row.name, row.boss_key),
            // A room that is not a source lever has its own script and words.
            None if matches!(lever, SourceBossLever::Room(_)) => return,
            None => {
                let Some(name) = self
                    .active_generation
                    .and_then(|generation| generation.native_gameplay())
                    .and_then(|content| creature_display_name(content, lever.creature()))
                else {
                    return;
                };
                (name, lever.boss_key())
            }
        };
        for (&(_, position, member, _), fence) in members.iter().zip(party) {
            let left = self
                .root
                .read_boss_cooldown_left(self.character, self.holder, *fence, boss)
                .await;
            let Ok(Some(left @ 1..)) = left else {
                continue;
            };
            let (own, about) = wait_words(name, left);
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
