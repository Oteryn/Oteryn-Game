//! What the World or a running boss fight must allow before a callback row runs: the
//! `callback_gate` rows of `content/quests/mechanic-tables`. No row of this kind is needed.
use super::mechanic_tables::{self, Key, leaked, leaked_option};
use super::world_callbacks::{ActorKind, Callback, Trigger};
use serde::Deserialize;

const MINUTES_PER_DAY: u16 = 1_440;
const MAX_TEXT: usize = 255;

/// Minutes of the World day. `from` belongs to the time and `to` does not. A time that starts
/// later than it ends goes over midnight.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldTime {
    pub from: u16,
    pub to: u16,
}

/// The part of a running boss fight that waits for the row, for one player of that fight.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FightPart {
    /// The writing desk, while Lokathmor stands still and his knowledge is free. The committed
    /// row releases him. Without a gate of this part the bare desk does.
    LibraryDesk,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallbackGate {
    #[serde(deserialize_with = "leaked")]
    pub callback: Key,
    #[serde(default)]
    pub world_time: Option<WorldTime>,
    #[serde(default)]
    pub fight: Option<FightPart>,
    /// What a refused player reads.
    #[serde(default, deserialize_with = "leaked_option")]
    pub message: Option<Key>,
    pub sources: Vec<String>,
}

impl CallbackGate {
    pub(super) fn check(&self) -> Result<(), String> {
        let valid = (self.world_time.is_some() || self.fight.is_some())
            && self.world_time.is_none_or(|time| {
                time.from != time.to && time.from < MINUTES_PER_DAY && time.to < MINUTES_PER_DAY
            })
            && self
                .message
                .is_none_or(|text| !text.trim().is_empty() && text.len() <= MAX_TEXT)
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid callback gate {}", self.callback))
    }
}

#[must_use]
pub fn rows() -> &'static [CallbackGate] {
    &mechanic_tables::get().callback_gates
}

#[must_use]
pub fn of(callback: &str) -> Option<&'static CallbackGate> {
    rows().iter().find(|row| row.callback == callback)
}

/// A gate is asked before a USE of a player and nowhere else.
pub(super) fn check_registry(callbacks: &[Callback]) -> Result<(), String> {
    check_callers(rows(), callbacks)
}

fn check_callers(rows: &[CallbackGate], callbacks: &[Callback]) -> Result<(), String> {
    let wrong = rows.iter().find(|row| {
        callbacks
            .iter()
            .find(|callback| callback.key == row.callback)
            .is_some_and(|callback| {
                callback.trigger != Trigger::Use || callback.actor_kind != ActorKind::Player
            })
    });
    wrong.map_or(Ok(()), |row| {
        Err(format!(
            "callback {}: a gate needs a USE of a player",
            row.callback
        ))
    })
}

#[cfg(test)]
#[path = "callback_gates_tests.rs"]
mod tests;
