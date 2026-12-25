//! LOOP-TRAIN-1 pure OFFLINE0/exercise planning with donor-verified exercise rates.
use oteryn_gameplay_domain::domain::character_build::{
    BuildFormula, DeathBuildState, MAX_BUILD_PROGRESS, cumulative_progress, relevel,
    relevel_paid_mana,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const POOL_SECONDS: u32 = 43_200;
/// Delay before a selected offline skill starts earning progress.
pub const OFFLINE_TRAINING_DELAY_SECONDS: u64 = 600;
/// One second of training at 100%, expressed in percentage-microseconds.
pub const BASE_TRAINING_SECOND: u128 = 100_000_000;
pub const MAX_OFFLINE_SECONDS: u64 = 21 * 24 * 60 * 60;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingRates {
    pub schema_version: u8,
    pub donor_revision: String,
    pub enabled: bool,
    pub source: String,
    pub offline_divisors: [u32; 8],
    pub percent_scale: u16,
    pub exercise_gains: [u64; 8],
    pub vocations: Vec<VocationRate>,
    pub statues: BTreeMap<String, usize>,
    /// Production item key to the donor's integer percentage (100 public, 110 house).
    pub dummies: BTreeMap<String, u16>,
    pub weapons: BTreeMap<String, ExerciseWeapon>,
}
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExerciseWeapon {
    pub family: usize,
    pub charges: u32,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VocationRate {
    pub vocation: String,
    pub top_attack_ms: u32,
    pub mana_amount: u32,
    pub top_mana_ticks_ms: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrainingUnavailable;

impl TrainingRates {
    /// Configuration is bounded and fail closed. Merely loading source candidates enables nothing.
    pub fn from_json(bytes: &[u8]) -> Result<Self, TrainingUnavailable> {
        if bytes.len() > 32_768 {
            return Err(TrainingUnavailable);
        }
        let rates: Self = serde_json::from_slice(bytes).map_err(|_| TrainingUnavailable)?;
        if rates.schema_version != 1
            || rates.donor_revision != "201189f871d23597b82caf88fd611454a2ddefb8"
            || rates.source.is_empty()
            || rates.percent_scale != 100
            || rates.vocations.is_empty()
            || rates.vocations.len() > 32
            || rates.statues.len() > 32
            || rates.dummies.len() > 32
            || rates.weapons.len() > 64
            || rates.exercise_gains[..7]
                .iter()
                .any(|gain| *gain == 0 || *gain > 1_000_000)
            || rates.exercise_gains[7] != 0
            || rates.offline_divisors[..7]
                .iter()
                .any(|v| *v == 0 || *v > 1000)
            || rates.statues.values().any(|family| *family > 5)
            || rates
                .dummies
                .values()
                .any(|percentage| !matches!(percentage, 100 | 110))
            || rates.weapons.values().any(|weapon| {
                weapon.family > 6 || !matches!(weapon.charges, 50 | 500 | 1800 | 14400)
            })
            || rates.vocations.iter().enumerate().any(|(i, v)| {
                v.vocation.is_empty()
                    || v.vocation.len() > 128
                    || v.top_attack_ms == 0
                    || v.mana_amount == 0
                    || v.mana_amount > 1_000_000
                    || rates.vocations[..i]
                        .iter()
                        .any(|prior| prior.vocation == v.vocation)
            })
        {
            return Err(TrainingUnavailable);
        }
        Ok(rates)
    }

    /// Crystal converts the Lua numeric gain to an integer for every charge. This means the
    /// 110% house-dummy multiplier raises 600 mana to 660, while 7.7 skill tries truncates to 7.
    pub fn exercise_gain(
        &self,
        family: usize,
        dummy_percentage: u16,
    ) -> Result<u64, TrainingUnavailable> {
        let base = *self
            .exercise_gains
            .get(family)
            .filter(|gain| **gain > 0)
            .ok_or(TrainingUnavailable)?;
        if !self
            .dummies
            .values()
            .any(|value| *value == dummy_percentage)
        {
            return Err(TrainingUnavailable);
        }
        base.checked_mul(u64::from(dummy_percentage))
            .map(|gain| gain / u64::from(self.percent_scale))
            .filter(|gain| *gain > 0)
            .ok_or(TrainingUnavailable)
    }

    pub fn offline_gain(
        &self,
        vocation: &str,
        family: usize,
        seconds: u32,
    ) -> Result<u64, TrainingUnavailable> {
        self.offline_gain_at_rate(
            vocation,
            family,
            seconds,
            u128::from(seconds) * BASE_TRAINING_SECOND,
        )
    }

    pub fn offline_gain_at_rate(
        &self,
        vocation: &str,
        family: usize,
        seconds: u32,
        skill_percent_micros: u128,
    ) -> Result<u64, TrainingUnavailable> {
        // Families 1..=6 match the exercise weapons (6 is the fist wraps); statues select 0..=5.
        if !self.enabled || family > 6 || seconds > POOL_SECONDS {
            return Err(TrainingUnavailable);
        }
        let rate = self
            .vocations
            .iter()
            .find(|rate| rate.vocation == vocation)
            .ok_or(TrainingUnavailable)?;
        // TibiaWiki Training School, Mathematics: magic earns 50% of promoted mana
        // regeneration; distance earns 12 tries/minute (two tries per five attack turns).
        let (numerator, denominator) = if family == 0 {
            (
                u64::from(rate.mana_amount),
                u64::from(if rate.top_mana_ticks_ms == 0 {
                    1000
                } else {
                    rate.top_mana_ticks_ms
                }) * 2,
            )
        } else {
            (
                if family == 5 { 2 } else { 1 },
                u64::from(rate.top_attack_ms) * u64::from(self.offline_divisors[family]),
            )
        };
        let gain = skill_percent_micros
            .checked_mul(1000 * u128::from(numerator))
            .ok_or(TrainingUnavailable)?
            / (BASE_TRAINING_SECOND * u128::from(denominator));
        u64::try_from(gain).map_err(|_| TrainingUnavailable)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfflinePlan {
    pub pool_after: u32,
    pub training_seconds: u32,
}

/// The durable owner, never the caller, supplies the qualified elapsed interval.
pub fn plan_offline(
    pool: u32,
    selected: Option<usize>,
    elapsed: u64,
) -> Result<OfflinePlan, TrainingUnavailable> {
    if pool > POOL_SECONDS || selected.is_some_and(|family| family > 5) {
        return Err(TrainingUnavailable);
    }
    let elapsed = elapsed.min(MAX_OFFLINE_SECONDS);
    // Get Help entry 178 excludes the first ten minutes from training and refill.
    let elapsed = if selected.is_some() {
        elapsed.saturating_sub(OFFLINE_TRAINING_DELAY_SECONDS)
    } else {
        elapsed
    };
    let trained = if selected.is_some() {
        elapsed.min(u64::from(pool))
    } else {
        0
    };
    Ok(OfflinePlan {
        pool_after: u32::try_from(
            (u64::from(pool) - trained + elapsed - trained).min(u64::from(POOL_SECONDS)),
        )
        .map_err(|_| TrainingUnavailable)?,
        training_seconds: u32::try_from(trained).map_err(|_| TrainingUnavailable)?,
    })
}

/// Advance through the existing native curves; no copied skill advancement loop.
pub fn add_gain<B: DeathBuildState>(
    before: &B,
    formula: &dyn BuildFormula,
    family: usize,
    gain: u64,
) -> Result<B, TrainingUnavailable> {
    if family > 6 || gain == 0 {
        return Err(TrainingUnavailable);
    }
    let (mut magic, mut skills) = (before.magic(), before.skills());
    let slot = if family == 0 {
        &mut magic
    } else {
        &mut skills[family - 1]
    };
    let floor = if family == 0 { 0 } else { 10 };
    let mut legacy = before.legacy_mana();
    let required = |level| formula.stored_required(legacy, before.vocation(), family, level);
    let next = slot.0.saturating_add(1);
    if required(next).is_none()
        && !(legacy && family == 0 && formula.required(before.vocation(), 0, next).is_some())
    {
        return Err(TrainingUnavailable);
    }
    let cumulative = cumulative_progress(slot.0, slot.1, floor, required)
        .checked_add(gain)
        .filter(|value| *value <= MAX_BUILD_PROGRESS)
        .ok_or(TrainingUnavailable)?;
    if family == 0 {
        (*slot, legacy) = relevel_paid_mana(formula, before.vocation(), *slot, legacy, cumulative);
    } else {
        *slot = relevel(cumulative, floor, required);
    }
    B::from_death_families(before.vocation(), magic, skills, legacy).ok_or(TrainingUnavailable)
}

#[cfg(test)]
#[path = "loop_training_tests.rs"]
mod tests;
