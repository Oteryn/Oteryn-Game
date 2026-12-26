//! Bounded source state operations reuse the fenced Quest evaluator.
use super::super::{QuestComparison, QuestEffect, QuestEffectKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StateCondition {
    Any,
    Between { minimum: i64, maximum: i64 },
    ElapsedAtLeast { seconds: u32 },
    ElapsedLessThan { seconds: u32 },
    InAnnualWindow { start: (u8, u8), end: (u8, u8) },
    NewAnnualWindow { start: (u8, u8), end: (u8, u8) },
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StateMutation {
    Add { value: i64 },
    AddAtLeast { value: i64, minimum: i64 },
    SetNow,
}

// Serde's internally tagged unit variants discard remaining fields even with
// deny_unknown_fields. Empty struct wire variants enforce the same closed shape
// as SQL while preserving the public unit variants and their serialized bytes.
impl<'de> Deserialize<'de> for StateCondition {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum Wire {
            Any {},
            Between { minimum: i64, maximum: i64 },
            ElapsedAtLeast { seconds: u32 },
            ElapsedLessThan { seconds: u32 },
            InAnnualWindow { start: (u8, u8), end: (u8, u8) },
            NewAnnualWindow { start: (u8, u8), end: (u8, u8) },
        }
        Ok(match Wire::deserialize(deserializer)? {
            Wire::Any {} => Self::Any,
            Wire::Between { minimum, maximum } => Self::Between { minimum, maximum },
            Wire::ElapsedAtLeast { seconds } => Self::ElapsedAtLeast { seconds },
            Wire::ElapsedLessThan { seconds } => Self::ElapsedLessThan { seconds },
            Wire::InAnnualWindow { start, end } => Self::InAnnualWindow { start, end },
            Wire::NewAnnualWindow { start, end } => Self::NewAnnualWindow { start, end },
        })
    }
}

impl<'de> Deserialize<'de> for StateMutation {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum Wire {
            Add { value: i64 },
            AddAtLeast { value: i64, minimum: i64 },
            SetNow {},
        }
        Ok(match Wire::deserialize(deserializer)? {
            Wire::Add { value } => Self::Add { value },
            Wire::AddAtLeast { value, minimum } => Self::AddAtLeast { value, minimum },
            Wire::SetNow {} => Self::SetNow,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StateOperation {
    pub track: String,
    pub from: StateCondition,
    pub effect: StateMutation,
}

impl StateOperation {
    pub fn valid(&self) -> bool {
        let condition = match self.from {
            StateCondition::Any => true,
            StateCondition::InAnnualWindow { start, end } => {
                self.effect == (StateMutation::Add { value: 0 })
                    && super::super::npc_rules::calendar::valid_window(start, end)
            }
            StateCondition::NewAnnualWindow { start, end } => {
                self.effect == StateMutation::SetNow
                    && super::super::npc_rules::calendar::valid_window(start, end)
            }
            StateCondition::Between { minimum, maximum } => minimum <= maximum,
            StateCondition::ElapsedAtLeast { seconds }
            | StateCondition::ElapsedLessThan { seconds } => {
                (1..=366 * 24 * 60 * 60).contains(&seconds)
            }
        };
        condition
            && self.track.len() <= 128
            && self.track.strip_prefix("oteryn:").is_some_and(|tail| {
                !tail.is_empty()
                    && tail.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b"._/:-".contains(&b)
                    })
            })
    }
    pub(crate) fn advances_reward_clock(&self) -> bool {
        self.effect == StateMutation::SetNow
            && matches!(
                self.from,
                StateCondition::ElapsedAtLeast { seconds: 1.. }
                    | StateCondition::NewAnnualWindow { .. }
            )
    }

    /// Time remains authoritative in the SQL transaction, not the conversation clock.
    pub fn advisory_holds(
        &self,
        catalogue: &super::QuestStateCatalogue,
        stored: &std::collections::BTreeMap<String, i64>,
    ) -> bool {
        let Some(track) = catalogue.track(&self.track) else {
            return false;
        };
        let value = stored.get(&self.track).copied().unwrap_or(track.initial);
        match self.from {
            StateCondition::Any
            | StateCondition::ElapsedAtLeast { .. }
            | StateCondition::NewAnnualWindow { .. }
            | StateCondition::InAnnualWindow { .. } => true,
            StateCondition::ElapsedLessThan { .. } => value > 0,
            StateCondition::Between { minimum, maximum } => (minimum..=maximum).contains(&value),
        }
    }

    pub fn quest_effect(&self) -> QuestEffect {
        QuestEffect {
            track: self.track.clone(),
            from: match self.from {
                StateCondition::Any => QuestComparison::Any,
                StateCondition::InAnnualWindow { start, end } => {
                    QuestComparison::InAnnualWindow { start, end }
                }
                StateCondition::NewAnnualWindow { start, end } => {
                    QuestComparison::NewAnnualWindow { start, end }
                }
                StateCondition::Between { minimum, maximum } => {
                    QuestComparison::Between(minimum, maximum)
                }
                StateCondition::ElapsedAtLeast { seconds } => {
                    QuestComparison::ElapsedAtLeast(i64::from(seconds))
                }
                StateCondition::ElapsedLessThan { seconds } => {
                    QuestComparison::ElapsedLessThan(i64::from(seconds))
                }
            },
            effect: match self.effect {
                StateMutation::Add { value } => QuestEffectKind::Add(value),
                StateMutation::AddAtLeast { value, minimum } => QuestEffectKind::AddAtLeast {
                    delta: value,
                    minimum,
                },
                StateMutation::SetNow => QuestEffectKind::SetNow,
            },
        }
    }
}

#[cfg(test)]
#[path = "state_ops_tests.rs"]
mod tests;
