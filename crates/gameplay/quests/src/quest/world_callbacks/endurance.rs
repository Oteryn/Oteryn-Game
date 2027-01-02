//! A room that must be endured: the clock runs while the player stays inside its areas.
use super::{ActorKind, Callback, Position, Trigger};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Crystal movements_tar.lua:49,71 and movements_ice.lua:9,34 count two seconds per beat.
pub const BEAT_SECONDS: u32 = 2;
const MAX_SECONDS: u32 = 600;
const MAX_AREAS: usize = 4;
const MAX_MESSAGES: usize = 8;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EnduranceArea {
    pub minimum: Position,
    pub maximum: Position,
}

impl EnduranceArea {
    fn contains(&self, at: Position) -> bool {
        at.floor == self.minimum.floor
            && (self.minimum.x..=self.maximum.x).contains(&at.x)
            && (self.minimum.y..=self.maximum.y).contains(&at.y)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EnduranceMessage {
    pub at_seconds: u32,
    pub text: String,
    /// Shown on the player with this line, in place of the effect of the beat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<u16>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Endurance {
    pub trial: String,
    pub areas: Vec<EnduranceArea>,
    /// The trial is passed at this count, for as long as the player stays online.
    pub seconds: u32,
    /// The magic effect on the player at every beat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<u16>,
    pub messages: Vec<EnduranceMessage>,
}

fn valid_trial(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_/".contains(&byte)
        })
}

impl Endurance {
    #[must_use]
    pub fn contains(&self, at: Position) -> bool {
        self.areas.iter().any(|area| area.contains(at))
    }

    fn valid(&self) -> bool {
        let beat = |seconds: u32| {
            (BEAT_SECONDS..=MAX_SECONDS).contains(&seconds) && seconds.is_multiple_of(BEAT_SECONDS)
        };
        valid_trial(&self.trial)
            && beat(self.seconds)
            && self
                .effect
                .into_iter()
                .chain(self.messages.iter().filter_map(|message| message.effect))
                .all(|effect| (1..=super::MAX_MAGIC_EFFECT).contains(&effect))
            && (1..=MAX_AREAS).contains(&self.areas.len())
            && self.areas.iter().all(|area| {
                area.minimum.floor == area.maximum.floor
                    && (-15..=0).contains(&area.minimum.floor)
                    && area.minimum.x <= area.maximum.x
                    && area.minimum.y <= area.maximum.y
            })
            && self.messages.len() <= MAX_MESSAGES
            && self
                .messages
                .windows(2)
                .all(|pair| pair[0].at_seconds < pair[1].at_seconds)
            && self.messages.iter().all(|message| {
                beat(message.at_seconds)
                    && message.at_seconds <= self.seconds
                    && (1..=512).contains(&message.text.len())
            })
    }
}

pub(super) fn valid(callback: &Callback) -> bool {
    let effects = &callback.effects;
    let player = callback.actor_kind == ActorKind::Player;
    effects.endurance.as_ref().is_none_or(|endurance| {
        player
            && callback.trigger == Trigger::StepIn
            && effects.requires_endurance.is_none()
            && endurance.valid()
    }) && effects.requires_endurance.as_ref().is_none_or(|trial| {
        player
            && matches!(callback.trigger, Trigger::StepIn | Trigger::Use)
            && callback.has_state_writes()
            && valid_trial(trial)
    })
}

/// A row that waits for a trial which no row starts could never run.
pub(super) fn check_registry(callbacks: &[Callback]) -> Result<(), String> {
    let started = callbacks
        .iter()
        .filter_map(|row| row.effects.endurance.as_ref())
        .map(|endurance| endurance.trial.as_str())
        .collect::<BTreeSet<_>>();
    callbacks
        .iter()
        .find(|row| {
            row.effects
                .requires_endurance
                .as_deref()
                .is_some_and(|trial| !started.contains(trial))
        })
        .map_or(Ok(()), |row| {
            Err(format!("callback {}: no row starts its trial", row.key))
        })
}
