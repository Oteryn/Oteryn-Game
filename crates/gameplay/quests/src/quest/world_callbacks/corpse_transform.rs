//! A selected runtime corpse can be changed once and resolve one authored outcome.
use crate::quest::reward_callbacks::ItemReward;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CorpseTransform {
    pub replacement: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternate_races: Vec<String>,
    pub magic_effect: u16,
    pub outcomes: Vec<CorpseOutcome>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CorpseOutcome {
    pub chance: u8,
    pub message: String,
    pub effect: CorpseOutcomeEffect,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CorpseOutcomeEffect {
    None {},
    Item {
        reward: ItemReward,
    },
    Spawn {
        creature: String,
    },
    EnergyDamage {
        ticks: u8,
        damage: u16,
        interval_ms: u16,
    },
}

impl CorpseTransform {
    pub(crate) fn valid(&self, appearance: u32) -> bool {
        self.replacement != 0
            && u32::from(self.replacement) != appearance
            && self.magic_effect != 0
            && self.alternate_races.len() <= 4
            && self.alternate_races.iter().all(|race| creature_key(race))
            && (1..=8).contains(&self.outcomes.len())
            && self
                .outcomes
                .iter()
                .map(|o| u16::from(o.chance))
                .sum::<u16>()
                == 100
            && self.outcomes.iter().all(|outcome| {
                outcome.chance != 0
                    && !outcome.message.trim().is_empty()
                    && outcome.message.len() <= 160
                    && match &outcome.effect {
                        CorpseOutcomeEffect::None {} => true,
                        CorpseOutcomeEffect::Item { reward } => {
                            reward.valid() && reward.key_number.is_none()
                        }
                        CorpseOutcomeEffect::Spawn { creature } => creature_key(creature),
                        CorpseOutcomeEffect::EnergyDamage {
                            ticks,
                            damage,
                            interval_ms,
                        } => {
                            (1..=20).contains(ticks)
                                && (1..=1_000).contains(damage)
                                && (100..=10_000).contains(interval_ms)
                        }
                    }
            })
    }

    pub fn outcome(&self, percentile: u8) -> Option<&CorpseOutcome> {
        let mut remaining = percentile;
        self.outcomes.iter().find(|outcome| {
            if let Some(next) = remaining.checked_sub(outcome.chance) {
                remaining = next;
                false
            } else {
                true
            }
        })
    }
}

fn creature_key(key: &str) -> bool {
    key.len() <= 160
        && key.strip_prefix("oteryn:creature.").is_some_and(|suffix| {
            !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpse_transform_partitions_every_percentile() -> Result<(), serde_json::Error> {
        let mut rule: CorpseTransform = serde_json::from_value(serde_json::json!({
            "replacement": 8889, "magic_effect": 3, "outcomes": [
                {"chance": 50, "message": "Miss", "effect": {"kind": "none"}},
                {"chance": 5, "message": "Rat", "effect": {"kind": "spawn", "creature": "oteryn:creature.rat"}},
                {"chance": 10, "message": "Nail", "effect": {"kind": "item", "reward": {"item": "oteryn:item.tibia.i953", "count": 1}}},
                {"chance": 5, "message": "Shock", "effect": {"kind": "energy_damage", "ticks": 5, "damage": 25, "interval_ms": 2000}},
                {"chance": 30, "message": "Part", "effect": {"kind": "item", "reward": {"item": "oteryn:item.tibia.i9233", "count": 1}}}
            ]
        }))?;
        assert!(rule.valid(8888));
        for (range, message) in [
            (0..50, "Miss"),
            (50..55, "Rat"),
            (55..65, "Nail"),
            (65..70, "Shock"),
            (70..100, "Part"),
        ] {
            for draw in range {
                assert_eq!(
                    rule.outcome(draw).map(|result| result.message.as_str()),
                    Some(message)
                );
            }
        }
        assert!(rule.outcome(100).is_none());
        assert!(!rule.valid(8889));
        rule.outcomes[0].chance -= 1;
        assert!(!rule.valid(8888));
        Ok(())
    }

    #[test]
    fn corpse_transform_binds_the_shipped_telas_journey() -> Result<(), String> {
        use crate::quest::{loader::load_embedded_quest_state, reward_callbacks};
        let loaded = load_embedded_quest_state("content-1").map_err(|err| format!("{err:?}"))?;
        let catalogue = loaded.catalogue();
        let rows = reward_callbacks::offered_for(catalogue)?;
        let key = |step: &str| format!("oteryn:quest-reward/shadows-of-yalahar/{step}");
        for step in [
            "m02-start",
            "m02-finish",
            "m03-start",
            "m03-finish",
            "m04-start",
            "m04-finish",
        ] {
            assert!(
                rows.iter().any(|row| row.key == key(step)),
                "{step} is callable"
            );
        }
        let tool = rows
            .iter()
            .find(|row| row.key == key("m04-disassemble"))
            .ok_or("disassembler")?;
        let target = tool.corpse_target.as_ref().ok_or("corpse target")?;
        let transform = target.transform.as_ref().ok_or("corpse transform")?;
        assert!(transform.valid(target.appearance));
        assert_eq!(tool.storage[0].minimum, 1);
        assert_eq!(
            catalogue.transition(&tool.key),
            Some(&reward_callbacks::primary_transition(tool)?)
        );
        Ok(())
    }
}
