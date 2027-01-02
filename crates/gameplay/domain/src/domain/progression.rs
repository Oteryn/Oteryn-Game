//! Pure, persistence-neutral Character experience projection.

use super::death::{DeathExperienceRule, PveDeathError, death_experience_loss_with_world_rule};
use oteryn_simulation_determinism::{ExactI64, NumericError, RoundingMode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressionRevisionContext<R> {
    pub profile: R,
    pub ruleset: R,
    pub content: R,
    pub simulation: R,
    pub evidence: R,
    pub declaration: R,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentProgressionSnapshot<S, M> {
    pub level: u32,
    pub total_experience: ExactI64,
    pub skill_progression: S,
    pub magic_progression: M,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelThreshold {
    pub level: u32,
    pub minimum_experience: ExactI64,
}

/// A finite oracle. `terminal_exclusive_experience` bounds the final listed level;
/// values outside the table fail closed rather than extrapolating a formula.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiniteProgressionPolicy<R, const N: usize> {
    pub context: ProgressionRevisionContext<R>,
    pub policy_revision: R,
    pub reward_revision: R,
    pub death_policy_revision: R,
    pub declared_difference_revision: R,
    pub thresholds: [LevelThreshold; N],
    pub terminal_exclusive_experience: ExactI64,
    /// D58/D68 pin the death loss to ratio 1/1 with `Floor` rounding; a death
    /// under any other ratio or rounding is rejected (`InvalidDeathPolicy`).
    pub death_loss_numerator: i64,
    pub death_loss_denominator: i64,
    pub death_loss_rounding: RoundingMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressionOperation<O, R> {
    AwardExperience {
        source_occurrence: O,
        reward_revision: R,
        amount: ExactI64,
    },
    /// Reference first player death (D58, D59, D66-D68): the loss is
    /// `domain::death::death_experience_loss_for_experience` (one source of truth), capped
    /// at the current experience so it never drops below 0; the level
    /// follows it.
    ApplyDeathExperienceLoss {
        death_occurrence: O,
        death_policy_revision: R,
        declared_difference_revision: R,
        /// `0..=death::MAX_REGULAR_BLESSINGS`.
        regular_blessings: u8,
        promoted_with_current_premium: bool,
    },
    /// Closed marker allowing callers to reject skill/proficiency families without
    /// translating them into an arbitrary signed experience delta.
    UnsupportedSkillOrProficiencyMutation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedProgressionOutcome<S, M> {
    pub level_before: u32,
    pub level_after: u32,
    pub experience_before: ExactI64,
    pub experience_after: ExactI64,
    pub experience_awarded: ExactI64,
    pub death_experience_lost: ExactI64,
    pub skill_progression: S,
    pub magic_progression: M,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressionCalculationError {
    RevisionMismatch,
    MissingThresholdOracle,
    InvalidPolicy,
    InvalidSnapshot,
    InvalidAward,
    ExperienceUnderflow,
    /// More regular blessings than D58 admits (`death::MAX_REGULAR_BLESSINGS`).
    TooManyBlessings,
    /// The death loss is not the pinned D58/D68 ratio 1/1 with `Floor`.
    InvalidDeathPolicy,
    Numeric(NumericError),
    UnsupportedOperation,
}

impl From<NumericError> for ProgressionCalculationError {
    fn from(value: NumericError) -> Self {
        Self::Numeric(value)
    }
}

pub fn calculate_progression<O, R, S, M, const N: usize>(
    snapshot: &CurrentProgressionSnapshot<S, M>,
    operation_context: &ProgressionRevisionContext<R>,
    operation_policy_revision: &R,
    operation: &ProgressionOperation<O, R>,
    policy: &FiniteProgressionPolicy<R, N>,
) -> Result<StagedProgressionOutcome<S, M>, ProgressionCalculationError>
where
    R: PartialEq,
    S: Clone,
    M: Clone,
{
    calculate_progression_with_bless(
        snapshot,
        operation_context,
        operation_policy_revision,
        operation,
        policy,
        0,
    )
}

/// The death owner supplies the Bless percentage captured at the exact lethal creature hit.
pub fn calculate_progression_with_bless<O, R, S, M, const N: usize>(
    snapshot: &CurrentProgressionSnapshot<S, M>,
    operation_context: &ProgressionRevisionContext<R>,
    operation_policy_revision: &R,
    operation: &ProgressionOperation<O, R>,
    policy: &FiniteProgressionPolicy<R, N>,
    bless_reduction_percent: u8,
) -> Result<StagedProgressionOutcome<S, M>, ProgressionCalculationError>
where
    R: PartialEq,
    S: Clone,
    M: Clone,
{
    calculate_progression_with_death_rule(
        snapshot,
        operation_context,
        operation_policy_revision,
        operation,
        policy,
        bless_reduction_percent,
        DeathExperienceRule::Standard,
    )
}

pub fn calculate_progression_with_death_rule<O, R, S, M, const N: usize>(
    snapshot: &CurrentProgressionSnapshot<S, M>,
    operation_context: &ProgressionRevisionContext<R>,
    operation_policy_revision: &R,
    operation: &ProgressionOperation<O, R>,
    policy: &FiniteProgressionPolicy<R, N>,
    bless_reduction_percent: u8,
    death_rule: DeathExperienceRule,
) -> Result<StagedProgressionOutcome<S, M>, ProgressionCalculationError>
where
    R: PartialEq,
    S: Clone,
    M: Clone,
{
    calculate_progression_with_opponents(
        snapshot,
        operation_context,
        operation_policy_revision,
        operation,
        policy,
        DeathLossModifiers {
            bless_reduction_percent,
            death_rule,
            opponent_levels: 0,
        },
    )
}

pub struct DeathLossModifiers {
    pub bless_reduction_percent: u8,
    pub death_rule: DeathExperienceRule,
    pub opponent_levels: u64,
}

/// Whole percentage of the nominal death penalty prevented by the level ratio.
pub fn unfair_reduction_percent(level: u32, opponent_levels: u64) -> i16 {
    (100 - unfair_fight_loss(level, opponent_levels, 100)) as i16
}

fn unfair_fight_loss(level: u32, opponent_levels: u64, loss: u128) -> u128 {
    let level = u64::from(level);
    if opponent_levels <= level {
        loss
    } else if opponent_levels >= level * 5 {
        loss / 5
    } else {
        loss * u128::from(level) / u128::from(opponent_levels)
    }
}

pub fn calculate_progression_with_opponents<O, R, S, M, const N: usize>(
    snapshot: &CurrentProgressionSnapshot<S, M>,
    operation_context: &ProgressionRevisionContext<R>,
    operation_policy_revision: &R,
    operation: &ProgressionOperation<O, R>,
    policy: &FiniteProgressionPolicy<R, N>,
    modifiers: DeathLossModifiers,
) -> Result<StagedProgressionOutcome<S, M>, ProgressionCalculationError>
where
    R: PartialEq,
    S: Clone,
    M: Clone,
{
    validate_policy(policy)?;
    if operation_context != &policy.context || operation_policy_revision != &policy.policy_revision
    {
        return Err(ProgressionCalculationError::RevisionMismatch);
    }
    let projected_current = project_level(snapshot.total_experience, policy)?;
    if snapshot.total_experience.get() < 0 || projected_current != snapshot.level {
        return Err(ProgressionCalculationError::InvalidSnapshot);
    }

    let zero = ExactI64::new(0);
    let (experience_after, awarded, lost) = match operation {
        ProgressionOperation::AwardExperience {
            reward_revision,
            amount,
            ..
        } => {
            if reward_revision != &policy.reward_revision {
                return Err(ProgressionCalculationError::RevisionMismatch);
            }
            if amount.get() <= 0 {
                return Err(ProgressionCalculationError::InvalidAward);
            }
            (
                snapshot.total_experience.checked_add(*amount)?,
                *amount,
                zero,
            )
        }
        ProgressionOperation::ApplyDeathExperienceLoss {
            death_policy_revision,
            declared_difference_revision,
            regular_blessings,
            promoted_with_current_premium,
            ..
        } => {
            if death_policy_revision != &policy.death_policy_revision
                || declared_difference_revision != &policy.declared_difference_revision
            {
                return Err(ProgressionCalculationError::RevisionMismatch);
            }
            if (
                policy.death_loss_numerator,
                policy.death_loss_denominator,
                policy.death_loss_rounding,
            ) != (1, 1, RoundingMode::Floor)
            {
                return Err(ProgressionCalculationError::InvalidDeathPolicy);
            }
            let raw = death_experience_loss_with_world_rule(
                snapshot.level,
                snapshot.total_experience,
                *regular_blessings,
                *promoted_with_current_premium,
                modifiers.bless_reduction_percent,
                modifiers.death_rule,
            )
            .map_err(|error| match error {
                PveDeathError::TooManyBlessings => ProgressionCalculationError::TooManyBlessings,
                PveDeathError::InvalidLevel => ProgressionCalculationError::InvalidSnapshot,
                _ => ProgressionCalculationError::Numeric(NumericError::Overflow),
            })?;
            let lost = i64::try_from(unfair_fight_loss(
                snapshot.level,
                modifiers.opponent_levels,
                raw,
            ))
            .unwrap_or(i64::MAX)
            .min(snapshot.total_experience.get());
            let after = snapshot.total_experience.checked_sub(ExactI64::new(lost))?;
            if after.get() < 0 {
                return Err(ProgressionCalculationError::ExperienceUnderflow);
            }
            (after, zero, ExactI64::new(lost))
        }
        ProgressionOperation::UnsupportedSkillOrProficiencyMutation => {
            return Err(ProgressionCalculationError::UnsupportedOperation);
        }
    };

    let level_after = project_level(experience_after, policy)?;
    Ok(StagedProgressionOutcome {
        level_before: snapshot.level,
        level_after,
        experience_before: snapshot.total_experience,
        experience_after,
        experience_awarded: awarded,
        death_experience_lost: lost,
        skill_progression: snapshot.skill_progression.clone(),
        magic_progression: snapshot.magic_progression.clone(),
    })
}

pub fn validate_policy<R, const N: usize>(
    policy: &FiniteProgressionPolicy<R, N>,
) -> Result<(), ProgressionCalculationError>
where
    R: PartialEq,
{
    if policy.context.declaration != policy.declared_difference_revision {
        return Err(ProgressionCalculationError::RevisionMismatch);
    }
    if N < 2 || policy.death_loss_numerator < 0 || policy.death_loss_denominator <= 0 {
        return Err(ProgressionCalculationError::InvalidPolicy);
    }
    for pair in policy.thresholds.windows(2) {
        let expected_level = pair[0]
            .level
            .checked_add(1)
            .ok_or(ProgressionCalculationError::Numeric(NumericError::Overflow))?;
        if pair[1].level != expected_level
            || pair[0].minimum_experience.get() < 0
            || pair[1].minimum_experience.get() <= pair[0].minimum_experience.get()
        {
            return Err(ProgressionCalculationError::InvalidPolicy);
        }
        pair[1]
            .minimum_experience
            .checked_sub(pair[0].minimum_experience)?;
    }
    let last = policy.thresholds[N - 1].minimum_experience;
    if policy.terminal_exclusive_experience.get() <= last.get() {
        return Err(ProgressionCalculationError::InvalidPolicy);
    }
    policy.terminal_exclusive_experience.checked_sub(last)?;
    Ok(())
}

fn project_level<R, const N: usize>(
    experience: ExactI64,
    policy: &FiniteProgressionPolicy<R, N>,
) -> Result<u32, ProgressionCalculationError> {
    if experience.get() < policy.thresholds[0].minimum_experience.get()
        || experience.get() >= policy.terminal_exclusive_experience.get()
    {
        return Err(ProgressionCalculationError::MissingThresholdOracle);
    }
    policy
        .thresholds
        .iter()
        .rev()
        .find(|entry| experience.get() >= entry.minimum_experience.get())
        .map(|entry| entry.level)
        .ok_or(ProgressionCalculationError::MissingThresholdOracle)
}

/// Concrete HP/mana projection data only. This neither selects a vocation curve nor proves
/// provenance, current authority, current pool contents or the right to install these maxima.
/// The native owner must supply level/maxima from the same qualified Character build state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelUpVitalMaxima {
    pub level: u32,
    pub max_health: u32,
    pub max_mana: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelUpVitalChange {
    pub health_maximum_gain: u32,
    pub mana_maximum_gain: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelUpVitalError {
    InvalidLevels,
    RegressingMaximum,
}

/// Checked differences, without deriving curves, changing current pools or authorizing writes.
pub fn calculate_level_up_vital_change(
    before: LevelUpVitalMaxima,
    after: LevelUpVitalMaxima,
) -> Result<LevelUpVitalChange, LevelUpVitalError> {
    if before.level == 0 || after.level <= before.level {
        return Err(LevelUpVitalError::InvalidLevels);
    }
    Ok(LevelUpVitalChange {
        health_maximum_gain: after
            .max_health
            .checked_sub(before.max_health)
            .ok_or(LevelUpVitalError::RegressingMaximum)?,
        mana_maximum_gain: after
            .max_mana
            .checked_sub(before.max_mana)
            .ok_or(LevelUpVitalError::RegressingMaximum)?,
    })
}

#[cfg(test)]
mod death_experience_tests {
    use super::*;

    #[test]
    fn unfair_fight_loss_keeps_the_minimum_fraction() {
        for (opponent_levels, expected) in [(0, 1_000), (50, 1_000), (100, 500), (300, 200)] {
            assert_eq!(unfair_fight_loss(50, opponent_levels, 1_000), expected);
        }
    }

    #[test]
    fn progression_death_uses_next_level_span_at_every_level()
    -> Result<(), ProgressionCalculationError> {
        let context = ProgressionRevisionContext {
            profile: (),
            ruleset: (),
            content: (),
            simulation: (),
            evidence: (),
            declaration: (),
        };
        let policy = FiniteProgressionPolicy {
            context: context.clone(),
            policy_revision: (),
            reward_revision: (),
            death_policy_revision: (),
            declared_difference_revision: (),
            thresholds: std::array::from_fn::<_, 2000, _>(|index| {
                let level = index as u32 + 1;
                LevelThreshold {
                    level,
                    minimum_experience: ExactI64::new(
                        super::super::death::canonical_experience_threshold(level)
                            .unwrap_or(u128::MAX) as i64,
                    ),
                }
            }),
            terminal_exclusive_experience: ExactI64::new(133_133_600_000),
            death_loss_numerator: 1,
            death_loss_denominator: 1,
            death_loss_rounding: RoundingMode::Floor,
        };
        for (level, experience, losses) in [
            (1, 0, [100, 70, 44, 14]),
            (10, 9_300, [3_700, 2_590, 1_628, 518]),
            (23, 156_200, [23_200, 16_240, 10_208, 3_248]),
            (24, 179_400, [25_400, 17_780, 11_176, 3_556]),
            (50, 1_847_300, [117_700, 82_390, 51_788, 16_478]),
            (
                400,
                1_050_779_800,
                [7_940_200, 5_558_140, 3_493_688, 1_111_628],
            ),
            (
                2000,
                132_933_899_800,
                [199_700_200, 139_790_140, 87_868_088, 27_958_028],
            ),
        ] {
            for (blessings, promoted, loss) in [
                (0, false, losses[0]),
                (0, true, losses[1]),
                (7, false, losses[2]),
                (7, true, losses[3]),
            ] {
                for experience in [experience, experience + 99] {
                    let snapshot = CurrentProgressionSnapshot {
                        level,
                        total_experience: ExactI64::new(experience),
                        skill_progression: (),
                        magic_progression: (),
                    };
                    let operation = ProgressionOperation::ApplyDeathExperienceLoss {
                        death_occurrence: (),
                        death_policy_revision: (),
                        declared_difference_revision: (),
                        regular_blessings: blessings,
                        promoted_with_current_premium: promoted,
                    };
                    let outcome =
                        calculate_progression(&snapshot, &context, &(), &operation, &policy)?;
                    let expected = loss.min(experience);
                    assert_eq!(
                        outcome.death_experience_lost.get(),
                        expected,
                        "level {level}, blessings {blessings}, promoted {promoted}"
                    );
                    assert_eq!(outcome.experience_after.get(), experience - expected);
                }
            }
        }
        Ok(())
    }
}

#[test]
fn unfair_fight_caps_reduction_and_floors_fractional_loss() {
    assert_eq!(unfair_reduction_percent(21, 0), 0);
    assert_eq!(unfair_reduction_percent(21, 42), 50);
    assert_eq!(unfair_reduction_percent(21, 120), 80);
    assert_eq!(unfair_fight_loss(21, 0, 101), 101);
    assert_eq!(unfair_fight_loss(21, 21, 101), 101);
    assert_eq!(unfair_fight_loss(21, 42, 101), 50);
    assert_eq!(unfair_fight_loss(21, 120, 101), 20);
}
