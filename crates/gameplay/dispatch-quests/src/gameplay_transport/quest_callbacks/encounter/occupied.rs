//! What a player reads when the room behind a lever, a door or a step tile is taken.

use crate::gameplay_transport::quest_callbacks::court_warlock::source_boss_lever;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, EncounterPhase, Trigger};
/// The words of `actions_bosses_levers.lua` for a room without one named boss.
pub const SOMEONE_INSIDE: &str = "It looks like there is someone inside.";

/// The row's own words come first. A boss lever names its boss as `boss_lever.lua` does, and a
/// step tile to one creature as the `actions_portal_minis_*.lua` scripts do. `None` for a room
/// that anybody may enter: its fight answers a use by itself.
pub fn words(callback: &Callback, display_name: impl Fn(&str) -> Option<String>) -> Option<String> {
    let encounter = callback.effects.encounter.as_ref()?;
    if let Some(EncounterPhase::BossRoom(room)) = &encounter.phase {
        if room.open {
            return None;
        }
        if let Some(words) = &room.busy {
            return Some(words.clone());
        }
    }
    if let Some(words) = &encounter.busy {
        return Some(words.clone());
    }
    let named = if let Some(lever) = source_boss_lever(callback) {
        display_name(lever.creature())
            .map(|boss| format!("There's already someone fighting with {boss}."))
    } else if callback.trigger == Trigger::StepIn
        && let [monster] = encounter.monsters.as_slice()
    {
        display_name(&monster.creature).map(|boss| format!("There's someone fighting with {boss}."))
    } else {
        None
    };
    Some(named.unwrap_or_else(|| SOMEONE_INSIDE.into()))
}
