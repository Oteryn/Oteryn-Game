//! Bounded reset rules. Native schedules delegate to the existing daily owner.
use crate::daily::{self, DailyWorldChanges};
use crate::scenario::{Action, Scenario};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const MAX_DEFINITIONS: usize = 256;
pub const MAX_CATALOGUE_BYTES: usize = 131_072;
pub const EMBEDDED: &str =
    include_str!("../../../../content/encounters/world-changes/runtime.json");

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub key: String,
    pub schedule: Schedule,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counter: Option<Counter>,
    pub sources: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Schedule {
    Cooperative {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        excluded_months: Vec<u8>,
        weekday: u8,
        first_day: u8,
        last_day: u8,
        scenario: Scenario,
    },
    NativeDaily {
        change: NativeChange,
    },
    AtReset {
        chance_permille: u16,
    },
    Calendar {
        months: Vec<u8>,
        days: Vec<u8>,
    },
    SeasonalReward {
        months: Vec<u8>,
        days: Vec<u8>,
        respawn_multiplier: u8,
        regeneration_multiplier: u8,
    },
    Rotation {
        period_epochs: u16,
        active_epoch: u16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeChange {
    FuryGates,
    Grimvale,
    TheirMastersVoice,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Counter {
    pub creature: String,
    pub kills: u32,
    pub initial_active: bool,
    pub active_on_goal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    changes: Vec<Definition>,
}

#[derive(Clone, Debug)]
pub struct Catalogue {
    document: Document,
    encoded: Vec<u8>,
    digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleError {
    Bounds,
    Definition,
    Schedule,
    NativeBinding,
    Encoding,
}

pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 100
        && key
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

impl Definition {
    pub fn validate(&self) -> Result<(), RuleError> {
        if !valid_key(&self.key)
            || self.sources.is_empty()
            || self.sources.len() > 16
            || self
                .sources
                .iter()
                .any(|s| s.is_empty() || s.len() > 512 || s.chars().any(char::is_control))
            || self.counter.as_ref().is_some_and(|c| {
                !c.creature.starts_with("oteryn:creature.")
                    || c.creature.len() > 256
                    || c.creature.chars().any(char::is_control)
                    || c.kills == 0
            })
        {
            return Err(RuleError::Definition);
        }
        match &self.schedule {
            Schedule::Cooperative {
                excluded_months,
                weekday,
                first_day,
                last_day,
                scenario,
            } if !(1..=7).contains(weekday)
                || !(1..=31).contains(first_day)
                || !(*first_day..=31).contains(last_day)
                || excluded_months.len() >= 12
                || excluded_months
                    .iter()
                    .any(|month| !(1..=12).contains(month))
                || excluded_months.iter().collect::<BTreeSet<_>>().len()
                    != excluded_months.len()
                || self.counter.is_some()
                || !scenario.is_valid() =>
            {
                Err(RuleError::Schedule)
            }
            Schedule::AtReset { chance_permille } if *chance_permille > 1000 => {
                Err(RuleError::Schedule)
            }
            Schedule::SeasonalReward {
                respawn_multiplier,
                regeneration_multiplier,
                ..
            } if self.counter.is_some()
                || !(1..=4).contains(respawn_multiplier)
                || !(1..=4).contains(regeneration_multiplier) =>
            {
                Err(RuleError::Schedule)
            }
            Schedule::Calendar { months, days } | Schedule::SeasonalReward { months, days, .. }
                if (months.is_empty() && days.is_empty())
                    || months.len() > 12
                    || days.len() > 31
                    || months.iter().any(|m| !(1..=12).contains(m))
                    || days.iter().any(|d| !(1..=31).contains(d))
                    || months.iter().collect::<BTreeSet<_>>().len() != months.len()
                    || days.iter().collect::<BTreeSet<_>>().len() != days.len() =>
            {
                Err(RuleError::Schedule)
            }
            Schedule::Rotation {
                period_epochs,
                active_epoch,
            } if *period_epochs == 0 || *period_epochs > 366 || active_epoch >= period_epochs => {
                Err(RuleError::Schedule)
            }
            _ => Ok(()),
        }
    }

    pub fn selected(
        &self,
        world: &[u8; 16],
        epoch: u64,
        month: u8,
        day: u8,
        native: &DailyWorldChanges,
    ) -> bool {
        self.selected_on(world, epoch, month, day, 0, native)
    }

    /// ISO weekday (Monday = 1) captured from the authoritative reset date.
    pub fn selected_on(
        &self,
        world: &[u8; 16],
        epoch: u64,
        month: u8,
        day: u8,
        iso_weekday: u8,
        native: &DailyWorldChanges,
    ) -> bool {
        if self.validate().is_err()
            || epoch == 0
            || !(1..=12).contains(&month)
            || !(1..=31).contains(&day)
            || native.reset_epoch != epoch
        {
            return false;
        }
        match &self.schedule {
            Schedule::Cooperative {
                excluded_months,
                weekday,
                first_day,
                last_day,
                ..
            } => {
                *weekday == iso_weekday
                    && (*first_day..=*last_day).contains(&day)
                    && !excluded_months.contains(&month)
            }
            Schedule::NativeDaily { change } => match change {
                NativeChange::FuryGates => native.fury_gates.is_some(),
                NativeChange::Grimvale => native.grimvale_full_moon,
                NativeChange::TheirMastersVoice => native.their_masters_voice,
            },
            Schedule::AtReset { chance_permille } => {
                let mut purpose = String::with_capacity(77);
                purpose.push_str("world-change/");
                for byte in Sha256::digest(self.key.as_bytes()).iter().copied() {
                    purpose.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
                    purpose.push(char::from(b"0123456789abcdef"[usize::from(byte & 15)]));
                }
                (u128::from(daily::draw_for_epoch(world, epoch, &purpose)) * 1000) >> 64
                    < u128::from(*chance_permille)
            }
            Schedule::Calendar { months, days } | Schedule::SeasonalReward { months, days, .. } => {
                (months.is_empty() || months.contains(&month))
                    && (days.is_empty() || days.contains(&day))
            }
            Schedule::Rotation {
                period_epochs,
                active_epoch,
            } => epoch % u64::from(*period_epochs) == u64::from(*active_epoch),
        }
    }
}

/// Whole-number rate factors for one committed World/reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeasonalRewards {
    pub respawn_multiplier: u8,
    pub regeneration_multiplier: u8,
}

impl Default for SeasonalRewards {
    fn default() -> Self {
        Self {
            respawn_multiplier: 1,
            regeneration_multiplier: 1,
        }
    }
}

impl Catalogue {
    /// Overlapping seasonal rewards use the strongest factor for each rate.
    pub fn seasonal_rewards(
        &self,
        world: &[u8; 16],
        epoch: u64,
        month: u8,
        day: u8,
        native: &DailyWorldChanges,
    ) -> SeasonalRewards {
        let mut rewards = SeasonalRewards::default();
        for definition in self.definitions() {
            if let Schedule::SeasonalReward {
                respawn_multiplier,
                regeneration_multiplier,
                ..
            } = definition.schedule
                && definition.selected(world, epoch, month, day, native)
            {
                rewards.respawn_multiplier = rewards.respawn_multiplier.max(respawn_multiplier);
                rewards.regeneration_multiplier =
                    rewards.regeneration_multiplier.max(regeneration_multiplier);
            }
        }
        rewards
    }

    pub fn from_definitions(changes: Vec<Definition>) -> Result<Self, RuleError> {
        let bytes = serde_json::to_vec(&Document { schema: 1, changes })
            .map_err(|_| RuleError::Encoding)?;
        Self::decode(&bytes)
    }
    pub fn embedded() -> Result<Self, RuleError> {
        Self::decode(EMBEDDED.as_bytes())
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, RuleError> {
        if bytes.len() > MAX_CATALOGUE_BYTES {
            return Err(RuleError::Bounds);
        }
        let mut document: Document =
            serde_json::from_slice(bytes).map_err(|_| RuleError::Encoding)?;
        if document.schema != 1 || document.changes.len() > MAX_DEFINITIONS {
            return Err(RuleError::Bounds);
        }
        document.changes.sort_by(|a, b| a.key.cmp(&b.key));
        let mut keys = BTreeSet::new();
        let mut scenario_keys = BTreeSet::new();
        let mut scenario_quests = BTreeSet::new();
        for definition in &document.changes {
            definition.validate()?;
            if !keys.insert(&definition.key) {
                return Err(RuleError::Definition);
            }
            if let Schedule::Cooperative { scenario, .. } = &definition.schedule
                && (!scenario_quests.insert(&scenario.quest)
                    || !scenario.keys().all(|key| scenario_keys.insert(key)))
            {
                return Err(RuleError::Definition);
            }
        }
        for (key, change) in [
            ("fury_gates", NativeChange::FuryGates),
            ("grimvale", NativeChange::Grimvale),
            ("their_masters_voice", NativeChange::TheirMastersVoice),
        ] {
            if !document.changes.iter().any(|d| {
                d.key == key
                    && d.schedule == (Schedule::NativeDaily { change })
                    && d.counter.is_none()
            }) {
                return Err(RuleError::NativeBinding);
            }
        }
        let encoded = serde_json::to_vec(&document).map_err(|_| RuleError::Encoding)?;
        if encoded.len() > MAX_CATALOGUE_BYTES {
            return Err(RuleError::Bounds);
        }
        let digest = Sha256::digest(&encoded).into();
        Ok(Self {
            document,
            encoded,
            digest,
        })
    }
    pub fn scenario_action(&self, transition: &str) -> Option<(&Definition, &Scenario, Action)> {
        self.definitions().iter().find_map(|definition| {
            let Schedule::Cooperative { scenario, .. } = &definition.schedule else {
                return None;
            };
            scenario
                .action(transition)
                .map(|action| (definition, scenario, action))
        })
    }
    pub fn definitions(&self) -> &[Definition] {
        &self.document.changes
    }
    pub fn encoded(&self) -> &[u8] {
        &self.encoded
    }
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bored_uses_the_authored_reset_chance() -> Result<(), String> {
        let catalogue = Catalogue::embedded().map_err(|error| format!("{error:?}"))?;
        let rule = catalogue
            .definitions()
            .iter()
            .find(|definition| definition.key == "bored")
            .ok_or("missing Bored runtime binding")?;
        assert!(matches!(
            rule.schedule,
            Schedule::AtReset {
                chance_permille: 82
            }
        ));
        Ok(())
    }

    #[test]
    fn winterlight_reward_week_uses_the_committed_reset_date() -> Result<(), String> {
        let catalogue = Catalogue::embedded().map_err(|error| format!("{error:?}"))?;
        let rule = catalogue
            .definitions()
            .iter()
            .find(|definition| definition.key == "winterlight_solstice")
            .ok_or("missing Winterlight runtime binding")?;
        let world = [1; 16];
        for (month, day, active) in [
            (12, 22, false),
            (1, 9, false),
            (1, 10, true),
            (1, 16, true),
            (1, 17, false),
        ] {
            let native = daily::roll_calendar(&world, 1, month, day);
            assert_eq!(rule.selected(&world, 1, month, day, &native), active);
            let expected = if active { 2 } else { 1 };
            assert_eq!(
                catalogue.seasonal_rewards(&world, 1, month, day, &native),
                SeasonalRewards {
                    respawn_multiplier: expected,
                    regeneration_multiplier: expected
                }
            );
        }
        Ok(())
    }

    #[test]
    fn seasonal_reward_rejects_unbounded_rates_and_counters() {
        let mut definition = Definition {
            key: "seasonal_reward".into(),
            schedule: Schedule::SeasonalReward {
                months: vec![1],
                days: vec![],
                respawn_multiplier: 5,
                regeneration_multiplier: 0,
            },
            counter: None,
            sources: vec!["test".into()],
        };
        assert_eq!(definition.validate(), Err(RuleError::Schedule));
        definition.schedule = Schedule::SeasonalReward {
            months: vec![1],
            days: vec![],
            respawn_multiplier: 2,
            regeneration_multiplier: 2,
        };
        assert_eq!(definition.validate(), Ok(()));
        definition.counter = Some(Counter {
            creature: "oteryn:creature.rat".into(),
            kills: 1,
            initial_active: false,
            active_on_goal: true,
        });
        assert_eq!(definition.validate(), Err(RuleError::Schedule));
    }

    #[test]
    fn catalogue_order_does_not_change_persisted_identity() -> Result<(), String> {
        let original = Catalogue::embedded().map_err(|error| format!("{error:?}"))?;
        let mut reordered = original.definitions().to_vec();
        reordered.reverse();
        let restored =
            Catalogue::from_definitions(reordered).map_err(|error| format!("{error:?}"))?;
        assert_eq!(original.encoded(), restored.encoded());
        assert_eq!(original.digest(), restored.digest());
        let decoded =
            Catalogue::decode(restored.encoded()).map_err(|error| format!("{error:?}"))?;
        assert_eq!(decoded.digest(), original.digest());
        Ok(())
    }

    #[test]
    fn catalogue_rejects_duplicate_and_rebound_native_rules() -> Result<(), String> {
        let original = Catalogue::embedded().map_err(|error| format!("{error:?}"))?;
        let mut duplicate = original.definitions().to_vec();
        duplicate.extend_from_slice(original.definitions());
        assert_eq!(
            Catalogue::from_definitions(duplicate).err(),
            Some(RuleError::Definition)
        );
        for key in ["fury_gates", "grimvale", "their_masters_voice"] {
            let mut modified = original.definitions().to_vec();
            for definition in &mut modified {
                if definition.key == key {
                    definition.schedule = Schedule::AtReset {
                        chance_permille: 1000,
                    };
                }
            }
            assert_eq!(
                Catalogue::from_definitions(modified).err(),
                Some(RuleError::NativeBinding),
                "accepted rebound native rule {key}"
            );
            let missing = original
                .definitions()
                .iter()
                .filter(|definition| definition.key != key)
                .cloned()
                .collect();
            assert_eq!(
                Catalogue::from_definitions(missing).err(),
                Some(RuleError::NativeBinding),
                "accepted missing native rule {key}"
            );
        }
        Ok(())
    }
}
