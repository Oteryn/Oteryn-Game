//! The Recifar gong teaches a five-light sequence at three fixed mechanisms.
use super::{QUEST, THALASSARA};
use crate::quest::{
    QuestRefusal, QuestTrackChange,
    world_callbacks::{Callback, Position, Trigger},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

crate::quest::const_facts::facts!(include_str!("../../../../../../content/quests/make-believe-gong.json"),
    attempt: Key,
    started: Key,
    pattern: Key,
    input: Key,
    length: usize,
    pulse_interval_us: u64,
    max_attempt: i64,
    max_clock: i64,
    phase: i64,
    completed: i64,
    wait_seconds: i64,
    prefix: Key,
    ordinal: u8,
    gong: (Key,Position,u16),
    red: (Key,Position,u16),
    blue: (Key,Position,u16),
    green: (Key,Position,u16),
);

pub const ATTEMPT: &str = DATA.attempt;
pub const STARTED: &str = DATA.started;
pub const PATTERN: &str = DATA.pattern;
pub const INPUT: &str = DATA.input;
pub const TRACKS: [&str; 5] = [THALASSARA, ATTEMPT, STARTED, PATTERN, INPUT];
pub const LENGTH: usize = DATA.length;
pub const PULSE_INTERVAL_US: u64 = DATA.pulse_interval_us;
const MAX_ATTEMPT: i64 = DATA.max_attempt;
const MAX_CLOCK: i64 = DATA.max_clock;
const PATTERN_COUNT: i64 = 3_i64.pow(LENGTH as u32);

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Interaction {
    Ring,
    Red,
    Blue,
    Green,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Red,
    Blue,
    Green,
}

impl Colour {
    pub const fn position(self) -> Position {
        match self {
            Self::Red => DATA.red.1,
            Self::Blue => DATA.blue.1,
            Self::Green => DATA.green.1,
        }
    }

    const fn from_index(index: i64) -> Self {
        match index {
            0 => Self::Red,
            1 => Self::Blue,
            _ => Self::Green,
        }
    }
}

impl Interaction {
    // Continue W15d's authored source-rule discriminants after Citadel Crystals (0–4).
    pub const fn action_code(self) -> u8 {
        match self {
            Self::Ring => 5,
            Self::Red => 6,
            Self::Blue => 7,
            Self::Green => 8,
        }
    }

    fn binding(self) -> (&'static str, Position, u16) {
        match self {
            Self::Ring => DATA.gong,
            Self::Red => DATA.red,
            Self::Blue => DATA.blue,
            Self::Green => DATA.green,
        }
    }

    pub fn accepts(self, callback: &Callback) -> bool {
        let (key, position, appearance) = self.binding();
        let bounds = [
            (DATA.phase, DATA.completed),
            (0, MAX_ATTEMPT),
            (0, MAX_CLOCK),
            (0, PATTERN_COUNT - 1),
            (0, LENGTH as i64),
        ];
        callback.quest == QUEST
            && callback.key.strip_prefix(DATA.prefix) == Some(key)
            && callback.trigger == Trigger::Use
            && callback.selector.position == Some(position)
            && callback.selector.native.as_ref().is_some_and(|source| {
                source.position == position
                    && source.ordinal == DATA.ordinal
                    && source.appearance == appearance
            })
            && callback.requires_world_admission
            && callback.item_on_target.is_none()
            && !callback.completes
            && !callback.reversible
            && !callback.return_on_failure
            && callback.requirements.is_none()
            && callback.lever.is_none()
            && callback.teleport.is_none()
            && callback.effects.is_empty()
            && callback.present.is_empty()
            && callback.offerings.is_empty()
            && callback.required_travel.is_empty()
            && callback.passages.is_empty()
            && callback.storage.len() == TRACKS.len()
            && TRACKS
                .into_iter()
                .zip(bounds)
                .all(|(track, (minimum, maximum))| {
                    callback.storage.iter().any(|state| {
                        state.track == track
                            && state.minimum == minimum
                            && state.maximum == maximum
                            && state.set == minimum
                            && !state.preserve
                            && !state.read_only
                    })
                })
    }

    pub fn commit_pattern(self, changes: &[QuestTrackChange]) -> Option<i64> {
        if self != Self::Ring {
            return None;
        }
        changes
            .iter()
            .find(|change| change.track == PATTERN)
            .map(|change| change.after)
    }

    pub fn message(self, changes: &[QuestTrackChange]) -> Option<&'static str> {
        if self == Self::Ring {
            return Some(
                "Watch the five lights, then use the three mechanisms in the order shown.",
            );
        }
        if changes
            .iter()
            .any(|change| change.track == THALASSARA && change.after == DATA.completed)
        {
            Some("The sequence opens the way into the excavations.")
        } else if changes
            .iter()
            .any(|change| change.track == STARTED && change.before > 0 && change.after == 0)
        {
            Some("The order was wrong. Strike the gong to try again.")
        } else {
            None
        }
    }

    pub(in crate::quest) fn apply(
        self,
        values: [i64; 5],
        now: i64,
    ) -> Result<[i64; 5], QuestRefusal> {
        let [phase, attempt, started, pattern, entered] = values;
        if phase != DATA.phase || !(1..=MAX_CLOCK).contains(&now) {
            return Err(QuestRefusal::StageMismatch);
        }
        if self == Self::Ring {
            if started > 0 && now.saturating_sub(started) <= DATA.wait_seconds {
                return Err(QuestRefusal::StageMismatch);
            }
            let attempt = attempt
                .checked_add(1)
                .filter(|&n| (1..=MAX_ATTEMPT).contains(&n))
                .ok_or(QuestRefusal::OutOfRange)?;
            // Current Global publishes the visible sequence and admits repeated colours.
            // A durable attempt and the writer's clock bind one deterministic demonstration.
            let digest = Sha256::new()
                .chain_update(now.to_be_bytes())
                .chain_update(attempt.to_be_bytes())
                .finalize();
            let pattern = i64::from(u16::from_be_bytes([digest[0], digest[1]])) % PATTERN_COUNT;
            return Ok([phase, attempt, now, pattern, 0]);
        }
        let step = usize::try_from(entered).map_err(|_| QuestRefusal::OutOfRange)?;
        if started <= 0 || now.saturating_sub(started) <= DATA.wait_seconds || step >= LENGTH {
            return Err(QuestRefusal::StageMismatch);
        }
        let pressed = match self {
            Self::Red => Colour::Red,
            Self::Blue => Colour::Blue,
            Self::Green => Colour::Green,
            Self::Ring => return Err(QuestRefusal::NotSupported),
        };
        let pattern_colours = order(pattern).ok_or(QuestRefusal::OutOfRange)?;
        if pattern_colours[step] != pressed {
            return Ok([phase, attempt, 0, pattern, 0]);
        }
        let entered = entered + 1;
        Ok([
            if entered == LENGTH as i64 {
                DATA.completed
            } else {
                phase
            },
            attempt,
            started,
            pattern,
            entered,
        ])
    }
}

pub fn order(mut pattern: i64) -> Option<[Colour; LENGTH]> {
    if !(0..PATTERN_COUNT).contains(&pattern) {
        return None;
    }
    Some(std::array::from_fn(|_| {
        let colour = Colour::from_index(pattern % 3);
        pattern /= 3;
        colour
    }))
}
