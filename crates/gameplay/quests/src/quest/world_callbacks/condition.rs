//! Source-authored, player-only condition changes on a committed world callback.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ConditionEffect {
    Apply(QuestCondition),
    Remove(QuestConditionKind),
    ApplyTogether(Vec<QuestCondition>),
    RemoveSource(String),
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QuestConditionKind {
    Outfit,
    Haste,
    Paralysis,
    Drunk,
    Invisible,
    Powerless,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub enum QuestCondition {
    Outfit {
        look_type: u32,
        duration_ms: Option<u32>,
        /// A creature appearance from the active spell appearance registry.
        creature: Option<String>,
    },
    ItemOutfit {
        item: String,
        duration_ms: Option<u32>,
    },
    Speed {
        paralysis: bool,
        duration_ms: u32,
        /// Crystal setFormula slopes, expressed as exact rational values.
        minimum: SpeedFormula,
        maximum: SpeedFormula,
    },
    Powerless {
        duration_ms: u32,
    },
    Drunk {
        duration_ms: u32,
    },
    Invisible {
        duration_ms: u32,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SpeedFormula {
    pub numerator: i32,
    pub denominator: u32,
    pub offset: i32,
}

impl QuestCondition {
    fn kind(&self) -> QuestConditionKind {
        match self {
            Self::Outfit { .. } | Self::ItemOutfit { .. } => QuestConditionKind::Outfit,
            Self::Speed { .. } => QuestConditionKind::Haste,
            Self::Drunk { .. } => QuestConditionKind::Drunk,
            Self::Invisible { .. } => QuestConditionKind::Invisible,
            Self::Powerless { .. } => QuestConditionKind::Powerless,
        }
    }

    fn valid(&self) -> bool {
        let key = |value: &str, prefix: &str| {
            value.len() > prefix.len()
                && value.starts_with(prefix)
                && super::super::valid_quest_key(value)
        };
        match self {
            Self::Outfit {
                look_type,
                duration_ms,
                creature,
            } => {
                *look_type != 0
                    && *duration_ms != Some(0)
                    && creature
                        .as_deref()
                        .is_none_or(|value| key(value, "oteryn:creature."))
            }
            Self::ItemOutfit { item, duration_ms } => {
                *duration_ms != Some(0) && key(item, "oteryn:item.")
            }
            Self::Speed {
                duration_ms,
                minimum,
                maximum,
                ..
            } => *duration_ms != 0 && minimum.denominator != 0 && maximum.denominator != 0,
            Self::Drunk { duration_ms }
            | Self::Invisible { duration_ms }
            | Self::Powerless { duration_ms } => *duration_ms != 0,
        }
    }
}

pub(super) fn valid(callback: &Callback) -> bool {
    callback.effects.condition.as_ref().is_none_or(|effect| {
        callback.actor_kind == ActorKind::Player
            && callback.effects.scene.is_none()
            && callback.effects.encounter.is_none()
            && callback.effects.party_transfer.is_none()
            && callback.effects.reward_door.is_none()
            && !callback.effects.restore_disguise
            && match effect {
                ConditionEffect::Apply(condition) => condition.valid(),
                ConditionEffect::Remove(_) => true,
                ConditionEffect::RemoveSource(source) => valid_source(source),
                ConditionEffect::ApplyTogether(conditions) => {
                    valid_group(conditions, QuestCondition::kind)
                        && conditions.iter().all(QuestCondition::valid)
                }
            }
    })
}

pub(super) fn valid_source(key: &str) -> bool {
    key.starts_with("oteryn:quest-callback/") && super::super::valid_quest_key(key)
}

fn valid_group<T>(items: &[T], kind: impl Fn(&T) -> QuestConditionKind) -> bool {
    (2..=3).contains(&items.len())
        && items.iter().enumerate().all(|(index, item)| {
            items[..index]
                .iter()
                .all(|previous| kind(previous) != kind(item))
        })
}
