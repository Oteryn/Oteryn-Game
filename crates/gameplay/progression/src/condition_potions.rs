//! Crystal 201189f `potions.lua:1-31,52-54,63,125-129`: four self skill conditions.
//! Q4/Q6 in PR #2782 explicitly corrects the unreachable achievement branch at :115-122.
use oteryn_gameplay_domain::domain::condition::ConditionValues;

use crate::item_use_achievement::Counted;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/condition-potion-effects.json"),
    duration_ms: u32,
    shield_ms: u32,
    achievement_total: u32,
    berserk: (i32,i32,i32,i32,i32),
    berserk_achievement: Key,
    mastermind: (i32,i32,i32,i32,i32),
    mastermind_achievement: Key,
    bullseye: (i32,i32,i32,i32,i32),
    bullseye_achievement: Key,
    transcendence: (i32,i32,i32,i32,i32),
    transcendence_achievement: Key,
);

pub const DURATION_MS: u32 = PROFILE.duration_ms;
/// The donor passes undefined bare JeanPierre* globals to lua_tonumber: nil becomes zero.
/// lua_enums.cpp:479-483 exports only AttrSubId_*; lua_functions_loader.hpp:74-88 is unchecked.
/// All four therefore replace the same slot. Using the intended 4/5/6 would change the donor.
pub const SUB_ID: u8 = 0;
pub const DEFINITION_REVISION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum ConditionPotion {
    Berserk,
    Mastermind,
    Bullseye,
    Transcendence,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PotionRule {
    condition: PotionCondition,
    vocations: Option<Vec<String>>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ConditionPotions {
    potions: std::collections::HashMap<String, PotionRule>,
}

// Invalid embedded data is a build defect. Never serve a partial catalogue.
#[allow(clippy::expect_used)]
static CONDITION_POTIONS: std::sync::LazyLock<ConditionPotions> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../content/items/condition-potions.json"
    ))
    .expect("invalid embedded ConditionPotions")
});

#[test]
fn loads_condition_potions() {
    let conditions = [
        PotionCondition::Skill(ConditionPotion::Berserk),
        PotionCondition::Skill(ConditionPotion::Mastermind),
        PotionCondition::Skill(ConditionPotion::Bullseye),
        PotionCondition::Skill(ConditionPotion::Transcendence),
        PotionCondition::Antidote,
        PotionCondition::MagicShield,
    ];
    assert_eq!(CONDITION_POTIONS.potions.len(), conditions.len());
    for condition in conditions {
        assert_eq!(PotionCondition::from_key(condition.key()), Some(condition));
    }
}

impl ConditionPotion {
    pub fn from_key(key: &str) -> Option<Self> {
        match PotionCondition::from_key(key)? {
            PotionCondition::Skill(skill) => Some(skill),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        PotionCondition::Skill(self).key()
    }

    pub fn allows_base_vocation(self, vocation: &str) -> bool {
        PotionCondition::Skill(self).allows_base_vocation(vocation)
    }

    pub const fn values(self) -> ConditionValues {
        let (magic_level, fist, melee, distance, shielding) = match self {
            Self::Berserk => PROFILE.berserk,
            Self::Mastermind => PROFILE.mastermind,
            Self::Bullseye => PROFILE.bullseye,
            Self::Transcendence => PROFILE.transcendence,
        };
        ConditionValues::SpellSkills {
            duration_ms: DURATION_MS,
            sub_id: SUB_ID,
            magic_level,
            fist,
            melee,
            distance,
            shielding,
        }
    }

    pub const fn achievement(self) -> Counted {
        Counted {
            key: match self {
                Self::Berserk => PROFILE.berserk_achievement,
                Self::Mastermind => PROFILE.mastermind_achievement,
                Self::Bullseye => PROFILE.bullseye_achievement,
                Self::Transcendence => PROFILE.transcendence_achievement,
            },
            total: PROFILE.achievement_total,
        }
    }
}

/// Source-qualified effects sharing the existing reserved item-condition transaction.
/// Crystal 201189f potions.lua:21-26,36-42,57,62,78-110,125-147.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum PotionCondition {
    Skill(ConditionPotion),
    Antidote,
    MagicShield,
}

impl From<ConditionPotion> for PotionCondition {
    fn from(value: ConditionPotion) -> Self {
        Self::Skill(value)
    }
}

impl PotionCondition {
    pub fn from_key(key: &str) -> Option<Self> {
        CONDITION_POTIONS
            .potions
            .get(key)
            .map(|rule| rule.condition)
    }

    fn entry(self) -> Option<(&'static str, &'static PotionRule)> {
        CONDITION_POTIONS
            .potions
            .iter()
            .find(|(_, rule)| rule.condition == self)
            .map(|(key, rule)| (key.as_str(), rule))
    }

    /// The load test proves that every condition has exactly one item.
    pub fn key(self) -> &'static str {
        self.entry().map_or("", |(key, _)| key)
    }

    pub const fn duration_ms(self) -> u32 {
        match self {
            Self::Skill(_) => DURATION_MS,
            Self::Antidote => 0,
            Self::MagicShield => PROFILE.shield_ms,
        }
    }

    pub const fn values(self) -> Option<ConditionValues> {
        match self {
            Self::Skill(potion) => Some(potion.values()),
            Self::Antidote => None,
            Self::MagicShield => Some(ConditionValues::ManaShield {
                duration_ms: PROFILE.shield_ms,
            }),
        }
    }

    pub fn allows_base_vocation(self, vocation: &str) -> bool {
        self.entry().is_some_and(|(_, rule)| {
            rule.vocations
                .as_ref()
                .is_none_or(|allowed| allowed.iter().any(|key| key == vocation))
        })
    }

    /// Lua's integer setter truncates the donor's positive floating-point formula.
    /// The wider intermediate also bounds the formula for the full actor fact domain.
    pub fn mana_shield_capacity(self, level: u32, magic_level: u32, max_mana: u32) -> u32 {
        if self != Self::MagicShield {
            return 0;
        }
        let capacity = (3_000 + 76 * u64::from(level) + 70 * u64::from(magic_level)) / 10;
        u32::try_from(capacity.min(u64::from(max_mana))).unwrap_or(max_mana)
    }

    pub const fn achievement(self) -> Option<Counted> {
        match self {
            Self::Skill(potion) => Some(potion.achievement()),
            // The antidote takes the donor's combat branch at :83-110.
            Self::Antidote => Some(crate::item_use_achievement::POTION_ADDICT),
            // The func branch at :115-123 never reaches the Potion Addict counter.
            Self::MagicShield => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_shield_source_formula_is_truncated_and_capped_by_maximum_mana() {
        let potion = PotionCondition::MagicShield;
        assert_eq!(potion.mana_shield_capacity(50, 12, 1_000), 764);
        assert_eq!(potion.mana_shield_capacity(14, 0, 1_000), 406);
        assert_eq!(potion.mana_shield_capacity(50, 12, 500), 500);
        assert_eq!(
            potion.mana_shield_capacity(u32::MAX, u32::MAX, u32::MAX),
            u32::MAX
        );
    }

    #[test]
    fn condition_potions_source_profiles_and_earnable_keys()
    -> Result<(), crate::achievement_catalogue::AchievementCatalogueError> {
        let catalogue =
            crate::achievement_catalogue::parse_shards(&crate::achievement_catalogue::SHARDS)?;
        for (potion, expected) in [
            (ConditionPotion::Berserk, (0, 0, 5, 0, -10)),
            (ConditionPotion::Mastermind, (3, 0, 0, 0, 0)),
            (ConditionPotion::Bullseye, (0, 0, 0, 5, -10)),
            (ConditionPotion::Transcendence, (0, 4, 0, 0, 0)),
        ] {
            assert_eq!(ConditionPotion::from_key(potion.key()), Some(potion));
            assert_eq!(
                potion.values(),
                ConditionValues::SpellSkills {
                    duration_ms: 600_000,
                    sub_id: 0,
                    magic_level: expected.0,
                    fist: expected.1,
                    melee: expected.2,
                    distance: expected.3,
                    shielding: expected.4,
                }
            );
            let counted = potion.achievement();
            assert_eq!(counted.total, 100);
            assert!(
                catalogue
                    .get(counted.key)
                    .is_some_and(|entry| !entry.retired)
            );
        }
        assert_eq!(ConditionPotion::from_key("oteryn:item.tibia.i266"), None);
        assert!(ConditionPotion::Berserk.allows_base_vocation("knight"));
        assert!(!ConditionPotion::Berserk.allows_base_vocation("monk"));
        assert!(ConditionPotion::Mastermind.allows_base_vocation("druid"));
        assert!(!ConditionPotion::Mastermind.allows_base_vocation("knight"));
        assert!(ConditionPotion::Bullseye.allows_base_vocation("paladin"));
        assert!(ConditionPotion::Transcendence.allows_base_vocation("none"));
        assert!(ConditionPotion::Transcendence.allows_base_vocation("knight"));
        Ok(())
    }
}
