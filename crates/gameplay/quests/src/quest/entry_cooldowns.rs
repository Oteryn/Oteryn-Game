//! The time that a player waits for a boss again after the lever of the room let the player in: the
//! `entry_cooldown` rows of `content/quests/mechanic-tables`, for a fight that a native module
//! runs. A `boss_room` fight names its own cooldown. No row of this kind is needed.
use super::mechanic_tables::{self, Key, leaked};
use super::world_callbacks::{ActorKind, Callback, EncounterPhase, Trigger};
use serde::Deserialize;

const MAX_COOLDOWN_S: u32 = 30 * 24 * 60 * 60;
const MAX_NAME: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryCooldown {
    /// The USE row of the lever.
    #[serde(deserialize_with = "leaked")]
    pub callback: Key,
    /// The creature, whose key ends like the key of its cooldown.
    #[serde(deserialize_with = "leaked")]
    pub boss: Key,
    /// The key of the stored cooldown. A `boss_ready` check of a script asks for the same key.
    #[serde(deserialize_with = "leaked")]
    pub boss_key: Key,
    /// The name in the words to a player who still has to wait.
    #[serde(deserialize_with = "leaked")]
    pub name: Key,
    pub cooldown_s: u32,
    pub sources: Vec<String>,
}

impl EntryCooldown {
    pub(super) fn check(&self) -> Result<(), String> {
        let suffix = self.boss.strip_prefix("oteryn:creature.");
        let valid = suffix.is_some()
            && suffix == self.boss_key.strip_prefix("oteryn:boss.")
            && !self.name.trim().is_empty()
            && self.name.len() <= MAX_NAME
            && (1..=MAX_COOLDOWN_S).contains(&self.cooldown_s)
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid entry cooldown {}", self.callback))
    }
}

#[must_use]
pub fn rows() -> &'static [EntryCooldown] {
    &mechanic_tables::get().entry_cooldowns
}

#[must_use]
pub fn of(callback: &str) -> Option<&'static EntryCooldown> {
    rows().iter().find(|row| row.callback == callback)
}

/// The row that writes the cooldown of this boss.
#[must_use]
pub fn of_boss(boss_key: &str) -> Option<&'static EntryCooldown> {
    rows().iter().find(|row| row.boss_key == boss_key)
}

pub(super) fn check_registry(callbacks: &[Callback]) -> Result<(), String> {
    check_levers(rows(), callbacks)
}

/// The paid entry stages the whole room before it writes, which only a fight without a personal
/// state and without a timer of its own can do.
fn check_levers(rows: &[EntryCooldown], callbacks: &[Callback]) -> Result<(), String> {
    let wrong = rows.iter().find(|row| {
        callbacks
            .iter()
            .find(|callback| callback.key == row.callback)
            .is_some_and(|callback| !pays_at_entry(callback, row.boss))
    });
    wrong.map_or(Ok(()), |row| {
        Err(format!(
            "callback {}: an entry cooldown needs the lever of a native fight with {}",
            row.callback, row.boss
        ))
    })
}

fn pays_at_entry(callback: &Callback, boss: &str) -> bool {
    callback.trigger == Trigger::Use
        && callback.actor_kind == ActorKind::Player
        && callback.storage.is_empty()
        && callback.effects.encounter_deployment.is_none()
        && callback.effects.encounter.as_ref().is_some_and(|room| {
            room.timing.is_none()
                && !room.players.is_empty()
                && room
                    .phase
                    .as_ref()
                    .is_some_and(|phase| !matches!(phase, EncounterPhase::BossRoom(_)))
                && room.monsters.iter().any(|monster| monster.creature == boss)
        })
}

#[cfg(test)]
#[path = "entry_cooldowns_tests.rs"]
mod tests;
