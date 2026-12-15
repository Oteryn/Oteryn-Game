//! Pure, persistence-neutral PvE player death outcome
//! (`REFERENCE-FIRST-PLAYER-DEATH-V1` §4.3, owner decisions D58, D59, D62, D65, D66, D68).
//!
//! The caller supplies only PvE deaths (D60). The Character transaction that commits this outcome
//! and the DUR-03 item moves that follow it are separate children (DEATH-1b, DEATH-3).

use super::character_build::{
    BuildFormula, DeathBuildState, MAX_BUILD_LEVEL, MAX_BUILD_PROGRESS, MIN_SKILL_LEVEL,
};
use oteryn_simulation_determinism::{
    DecisionError, DecisionOccurrenceId, ExactI64, GameplayDecisionRoot, deterministic_decision_u64,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeathBuildLossError {
    InvalidExperienceLoss,
    InvalidBuild,
}

/// D58 / NIGHT-W1 decision 19: death preserves all eight build families exactly.
/// The caller supplies the actual capped XP loss and current content formula;
/// existing input validation still applies. Vocation, levels and progress stay
/// unchanged, so new deaths require NULL death-build fields.
pub fn calculate_death_build_loss<S: DeathBuildState>(
    formula: &dyn BuildFormula,
    before: &S,
    experience_before: ExactI64,
    experience_lost: ExactI64,
) -> Result<S, DeathBuildLossError> {
    let mut families = [(0, 0); 8];
    families[0] = before.magic();
    families[1..].copy_from_slice(&before.skills());
    let families = calculate_death_build_family_loss(
        families,
        experience_before,
        experience_lost,
        |family, next| {
            formula.stored_required(before.legacy_mana(), before.vocation(), family, next)
        },
    )?;
    let mut skills = [(0, 0); 7];
    skills.copy_from_slice(&families[1..]);
    S::from_death_families(before.vocation(), families[0], skills, before.legacy_mana())
        .ok_or(DeathBuildLossError::InvalidBuild)
}

/// Persistence-neutral value boundary of [`calculate_death_build_loss`]. Native
/// writers compiled in an independent test crate use the same arithmetic without
/// substituting a second copy of the durable Rust types for the library's types.
pub fn calculate_death_build_family_loss(
    families: [(u16, u64); 8],
    experience_before: ExactI64,
    experience_lost: ExactI64,
    required: impl Fn(usize, u16) -> Option<u64>,
) -> Result<[(u16, u64); 8], DeathBuildLossError> {
    let experience = u64::try_from(experience_before.get())
        .map_err(|_| DeathBuildLossError::InvalidExperienceLoss)?;
    let lost = u64::try_from(experience_lost.get())
        .map_err(|_| DeathBuildLossError::InvalidExperienceLoss)?;
    if lost > experience {
        return Err(DeathBuildLossError::InvalidExperienceLoss);
    }
    for (family, (level, progress)) in families.iter().enumerate() {
        let floor = if family == 0 { 0 } else { MIN_SKILL_LEVEL };
        let required = |next| required(family, next);
        // A missing requirement above the current level is the accepted ceiling,
        // but an unreachable current level or already-paid next level is invalid.
        if !(floor..=MAX_BUILD_LEVEL).contains(level)
            || *progress > MAX_BUILD_PROGRESS
            || !(floor.saturating_add(1)..=*level)
                .all(|next| required(next).is_some_and(|value| value > 0))
            || (*level < MAX_BUILD_LEVEL
                && required(*level + 1).is_some_and(|value| value == 0 || *progress >= value))
        {
            return Err(DeathBuildLossError::InvalidBuild);
        }
    }
    Ok(families)
}

/// Global has 7 regular blessings (tibia.com products 6-3.1); Twist of Fate is PvP-only.
pub const MAX_REGULAR_BLESSINGS: u8 = 7;
/// D65: no item loss up to and including this level. The post-Newhaven Global value at the
/// target date is `UNKNOWN`; this constant is the decided Reference value.
pub const ITEM_LOSS_EXEMPT_MAX_LEVEL: u32 = 8;
/// §4.3.3: the Amulet of Loss is selected only below this blessing count.
pub const AMULET_OF_LOSS_BLESSINGS_EXCLUSIVE: u8 = 5;

const ITEM_LOSS_DRAW_PURPOSE: &str = "oteryn.death.item_loss.v1";
const PER_MILLE: u128 = 1_000;
/// D62, indexed by `min(blessings, 5)`: chance in per mille that a container is lost.
pub const CONTAINER_LOSS_PER_MILLE: [u16; 6] = [1_000, 700, 450, 250, 100, 0];
/// D62, indexed by `min(blessings, 5)`: chance in per mille that another equipped item is lost.
pub const EQUIPMENT_LOSS_PER_MILLE: [u16; 6] = [100, 70, 45, 25, 10, 0];

/// Character equipment slots, in canonical order. The discriminant is the slot's draw index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EquipmentSlot {
    Head = 0,
    Necklace = 1,
    Container = 2,
    Armor = 3,
    RightHand = 4,
    LeftHand = 5,
    Legs = 6,
    Feet = 7,
    Ring = 8,
    Ammo = 9,
}

impl EquipmentSlot {
    pub const COUNT: usize = 10;

    const fn draw_index(self) -> u64 {
        self as u64
    }

    const fn loss_per_mille(self, ladder_step: usize) -> u16 {
        match self {
            Self::Container => CONTAINER_LOSS_PER_MILLE[ladder_step],
            _ => EQUIPMENT_LOSS_PER_MILLE[ladder_step],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquippedItem<I> {
    pub slot: EquipmentSlot,
    pub item: I,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PveDeathInput<'a, I> {
    pub level: u32,
    pub total_experience: ExactI64,
    /// Held regular blessings, `0..=MAX_REGULAR_BLESSINGS`.
    pub regular_blessings: u8,
    /// Promoted AND Premium current at the death transaction (D66, Premium decision D76).
    pub promotion_benefit_current: bool,
    pub has_vocation: bool,
    /// Occupied equipment slots, at most one item per slot, in any order.
    pub equipment: &'a [EquippedItem<I>],
    /// The item in the necklace slot is an Amulet of Loss.
    pub necklace_is_amulet_of_loss: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PveDeathOutcome<I> {
    pub experience_lost: ExactI64,
    pub experience_after: ExactI64,
    /// Every held regular blessing is consumed (§4.3.2).
    pub blessings_consumed: u8,
    /// The Amulet of Loss selected for a DUR-03 destroy (§4.3.3, §4.4).
    pub amulet_of_loss_consumed: Option<I>,
    /// The lost-item set in canonical slot order; a container is lost with its contents.
    pub lost_items: Vec<EquippedItem<I>>,
    /// The character lost the item in its container slot, so it receives an empty bag there
    /// (tibia.com manual §5.1.11). The bag is minted by a DUR-03 operation after the item moves.
    pub grants_empty_bag: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PveDeathError {
    InvalidLevel,
    NegativeExperience,
    TooManyBlessings,
    InvalidBlessReduction,
    DuplicateSlot,
    AmuletOfLossNotWorn,
    Overflow,
    Decision(DecisionError),
}

impl From<DecisionError> for PveDeathError {
    fn from(value: DecisionError) -> Self {
        Self::Decision(value)
    }
}

/// World-specific factors applied to death experience loss.
#[derive(Clone, Copy)]
pub enum DeathExperienceRule {
    Standard,
    RetroOpen,
    RetroHardcore,
}

/// Level-span estimate with additive blessing/promotion reductions and floor rounding.
/// For a character’s actual loss, use [`death_experience_loss_for_experience`].
pub fn death_experience_loss(
    level: u32,
    regular_blessings: u8,
    promotion_benefit_current: bool,
) -> Result<u128, PveDeathError> {
    death_experience_loss_with_bless(level, regular_blessings, promotion_benefit_current, 0)
}

/// Level-span estimate including an optional 6%, 9% or 12% residual Bless reduction.
pub fn death_experience_loss_with_bless(
    level: u32,
    regular_blessings: u8,
    promotion_benefit_current: bool,
    bless_reduction_percent: u8,
) -> Result<u128, PveDeathError> {
    experience_loss(
        level,
        None,
        regular_blessings,
        promotion_benefit_current,
        bless_reduction_percent,
        DeathExperienceRule::Standard,
    )
}

/// Below level 24, loss uses current experience. From level 24 it uses the next-level span.
/// Callers cap the reduced loss at current experience.
pub fn death_experience_loss_for_experience(
    level: u32,
    total_experience: ExactI64,
    regular_blessings: u8,
    promotion_benefit_current: bool,
    bless_reduction_percent: u8,
) -> Result<u128, PveDeathError> {
    death_experience_loss_with_world_rule(
        level,
        total_experience,
        regular_blessings,
        promotion_benefit_current,
        bless_reduction_percent,
        DeathExperienceRule::Standard,
    )
}

pub fn death_experience_loss_with_world_rule(
    level: u32,
    total_experience: ExactI64,
    regular_blessings: u8,
    promotion_benefit_current: bool,
    bless_reduction_percent: u8,
    rule: DeathExperienceRule,
) -> Result<u128, PveDeathError> {
    if total_experience.get() < 0 {
        return Err(PveDeathError::NegativeExperience);
    }
    experience_loss(
        level,
        Some(total_experience),
        regular_blessings,
        promotion_benefit_current,
        bless_reduction_percent,
        rule,
    )
}

fn experience_loss(
    level: u32,
    total_experience: Option<ExactI64>,
    regular_blessings: u8,
    promotion_benefit_current: bool,
    bless_reduction_percent: u8,
    rule: DeathExperienceRule,
) -> Result<u128, PveDeathError> {
    if level == 0 {
        return Err(PveDeathError::InvalidLevel);
    }
    if regular_blessings > MAX_REGULAR_BLESSINGS {
        return Err(PveDeathError::TooManyBlessings);
    }
    if !matches!(bless_reduction_percent, 0 | 6 | 9 | 12) {
        return Err(PveDeathError::InvalidBlessReduction);
    }
    // Canary and Crystal credit 6.31% per regular blessing in Retro PvP.
    // Global Retro Hardcore raises the base penalty from 10 to 16.
    let (blessing_basis_points, base_percent) = match rule {
        DeathExperienceRule::Standard => (800, 100),
        DeathExperienceRule::RetroOpen => (631, 100),
        DeathExperienceRule::RetroHardcore => (631, 160),
    };
    if let Some(experience) = total_experience.filter(|_| level < 24) {
        // Crystal 201189f8 player.cpp:7291–7314, 4076–4086 and 4113–4119.
        // Preserve the order of the double operations before rounding up.
        let mut reduction =
            f64::from(regular_blessings) * (blessing_basis_points as f64 / 100.0) / 100.0;
        if reduction >= 0.4 {
            reduction = 0.5;
        }
        if promotion_benefit_current {
            reduction += 0.3;
        }
        let base = base_percent as f64 / 10.0;
        let mut loss_percent = base - (base * reduction);
        loss_percent -= loss_percent * (f64::from(bless_reduction_percent) / 100.0);
        return Ok((experience.get() as f64 * (loss_percent / 100.0)).ceil() as u128);
    }
    let blessing_reduction = blessing_basis_points * u128::from(regular_blessings);
    let basis_points_kept =
        10_000 - blessing_reduction - if promotion_benefit_current { 3_000 } else { 0 };
    let next = level.checked_add(1).ok_or(PveDeathError::InvalidLevel)?;
    let span = canonical_experience_threshold(next)?
        .checked_sub(canonical_experience_threshold(level)?)
        .ok_or(PveDeathError::Overflow)?;
    span.checked_mul(basis_points_kept)
        .and_then(|value| value.checked_mul(base_percent))
        .and_then(|value| value.checked_mul(100 - u128::from(bless_reduction_percent)))
        .map(|value| value / 100_000_000)
        .ok_or(PveDeathError::Overflow)
}

// Decode the same canonical native progression section that CharacterProgressionContent
// admits; no formula or independently maintained experience thresholds live here.
#[derive(serde::Deserialize)]
struct CanonicalProgressionSection {
    experience_table: CanonicalExperienceTable,
}

#[derive(serde::Deserialize)]
struct CanonicalExperienceTable {
    levels: Vec<CanonicalExperienceThreshold>,
    terminal_exclusive_experience: String,
}

#[derive(serde::Deserialize)]
struct CanonicalExperienceThreshold {
    level: u32,
    minimum_experience: String,
}

/// Threshold from the canonical progression section, including its terminal boundary.
pub(crate) fn canonical_experience_threshold(level: u32) -> Result<u128, PveDeathError> {
    static SECTION: std::sync::OnceLock<Option<CanonicalProgressionSection>> =
        std::sync::OnceLock::new();
    let table = &SECTION
        .get_or_init(|| {
            serde_json::from_slice(include_bytes!(
                "../../../../../rulesets/character/experience/native-section.json"
            ))
            .ok()
        })
        .as_ref()
        .ok_or(PveDeathError::Overflow)?
        .experience_table;
    let index = usize::try_from(level.checked_sub(1).ok_or(PveDeathError::InvalidLevel)?)
        .map_err(|_| PveDeathError::InvalidLevel)?;
    let threshold = if index == table.levels.len() {
        &table.terminal_exclusive_experience
    } else {
        &table
            .levels
            .get(index)
            .filter(|row| row.level == level)
            .ok_or(PveDeathError::InvalidLevel)?
            .minimum_experience
    };
    threshold.parse().map_err(|_| PveDeathError::Overflow)
}

pub fn calculate_pve_death<I: Clone>(
    input: &PveDeathInput<'_, I>,
    decision_root: &GameplayDecisionRoot,
    death_occurrence: DecisionOccurrenceId,
) -> Result<PveDeathOutcome<I>, PveDeathError> {
    calculate_pve_death_with_bless(input, 0, decision_root, death_occurrence)
}

/// Uses the same PvE death outcome, with a current Bless reduction applied to experience only.
/// The owning transaction must resolve the reduction from the assignment to the lethal creature.
pub fn calculate_pve_death_with_bless<I: Clone>(
    input: &PveDeathInput<'_, I>,
    bless_reduction_percent: u8,
    decision_root: &GameplayDecisionRoot,
    death_occurrence: DecisionOccurrenceId,
) -> Result<PveDeathOutcome<I>, PveDeathError> {
    let experience = input.total_experience.get();
    if experience < 0 {
        return Err(PveDeathError::NegativeExperience);
    }
    let raw_loss = death_experience_loss_for_experience(
        input.level,
        input.total_experience,
        input.regular_blessings,
        input.promotion_benefit_current,
        bless_reduction_percent,
    )?;
    let experience_lost = i64::try_from(raw_loss).unwrap_or(i64::MAX).min(experience);

    let mut equipment: Vec<EquippedItem<I>> = input.equipment.to_vec();
    equipment.sort_by_key(|entry| entry.slot);
    if equipment
        .windows(2)
        .any(|pair| pair[0].slot == pair[1].slot)
    {
        return Err(PveDeathError::DuplicateSlot);
    }
    let necklace = equipment
        .iter()
        .find(|entry| entry.slot == EquipmentSlot::Necklace);
    if input.necklace_is_amulet_of_loss && necklace.is_none() {
        return Err(PveDeathError::AmuletOfLossNotWorn);
    }

    let amulet_of_loss_consumed = if input.necklace_is_amulet_of_loss
        && input.regular_blessings < AMULET_OF_LOSS_BLESSINGS_EXCLUSIVE
    {
        necklace.map(|entry| entry.item.clone())
    } else {
        None
    };
    let exempt = input.level <= ITEM_LOSS_EXEMPT_MAX_LEVEL || !input.has_vocation;
    let lost_items = if exempt || amulet_of_loss_consumed.is_some() {
        Vec::new()
    } else {
        let ladder_step = usize::from(input.regular_blessings.min(5));
        let mut lost = Vec::new();
        for entry in equipment {
            let chance = entry.slot.loss_per_mille(ladder_step);
            if chance == 0 {
                continue;
            }
            let draw = deterministic_decision_u64(
                decision_root,
                death_occurrence,
                ITEM_LOSS_DRAW_PURPOSE,
                entry.slot.draw_index(),
            )?;
            if per_mille_roll(draw) < chance {
                lost.push(entry);
            }
        }
        lost
    };

    let grants_empty_bag = lost_items
        .iter()
        .any(|lost| lost.slot == EquipmentSlot::Container);
    Ok(PveDeathOutcome {
        experience_lost: ExactI64::new(experience_lost),
        experience_after: ExactI64::new(experience - experience_lost),
        blessings_consumed: input.regular_blessings,
        amulet_of_loss_consumed,
        lost_items,
        grants_empty_bag,
    })
}

/// Maps a uniform `u64` onto `0..1000` by multiply-shift, without modulo bias.
pub fn per_mille_roll(draw: u64) -> u16 {
    // The product is below 1000 · 2^64, so the shifted value is below 1000.
    u16::try_from((u128::from(draw) * PER_MILLE) >> 64).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod experience_tests {
    use super::*;

    #[test]
    fn pve_death_matches_crystal_level_ten_probe() -> Result<(), PveDeathError> {
        let input = PveDeathInput::<u8> {
            level: 10,
            total_experience: ExactI64::new(9_300),
            regular_blessings: 0,
            promotion_benefit_current: false,
            has_vocation: true,
            equipment: &[],
            necklace_is_amulet_of_loss: false,
        };
        let outcome = calculate_pve_death(
            &input,
            &GameplayDecisionRoot::from_bytes([7; 32]),
            DecisionOccurrenceId::from_bytes([1; 16]),
        )?;
        assert_eq!(outcome.experience_lost.get(), 930);
        assert_eq!(outcome.experience_after.get(), 8_370);
        Ok(())
    }

    #[test]
    fn low_level_death_loss_matches_crystal_reduction_order() -> Result<(), PveDeathError> {
        for (level, experience, blessings, promoted, losses) in [
            (1, 0, 0, false, [0, 0, 0, 0]),
            (1, 99, 7, true, [2, 2, 2, 2]),
            (10, 9_300, 0, false, [930, 875, 847, 819]),
            // Crystal's double multiplication yields 651.0000000000001 before ceil.
            (10, 9_300, 0, true, [652, 612, 593, 573]),
            (10, 9_300, 4, false, [633, 595, 576, 557]),
            (10, 9_300, 5, false, [465, 438, 424, 410]),
            (10, 9_300, 5, true, [186, 175, 170, 164]),
            (10, 9_300, 7, false, [465, 438, 424, 410]),
            (10, 9_300, 7, true, [186, 175, 170, 164]),
            (10, 9_399, 0, false, [940, 884, 856, 828]),
            (23, 156_200, 0, false, [15_620, 14_683, 14_215, 13_746]),
            (23, 179_399, 0, false, [17_940, 16_864, 16_326, 15_788]),
        ] {
            for (bless, expected) in [0, 6, 9, 12].into_iter().zip(losses) {
                assert_eq!(
                    death_experience_loss_for_experience(
                        level,
                        ExactI64::new(experience),
                        blessings,
                        promoted,
                        bless,
                    )?,
                    expected,
                    "level {level}, XP {experience}, blessings {blessings}, promoted {promoted}, Bless {bless}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn pve_death_uses_next_level_span_from_level_twenty_four() -> Result<(), PveDeathError> {
        let root = GameplayDecisionRoot::from_bytes([7; 32]);
        let occurrence = DecisionOccurrenceId::from_bytes([1; 16]);
        for (level, experience, losses) in [
            (24, 179_400, [25_400, 17_780, 11_176, 3_556]),
            (50, 1_847_300, [117_700, 82_390, 51_788, 16_478]),
            (100, 15_694_800, [485_200, 339_640, 213_488, 67_928]),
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
                    for bless in [0, 6, 9, 12] {
                        let input = PveDeathInput::<u8> {
                            level,
                            total_experience: ExactI64::new(experience),
                            regular_blessings: blessings,
                            promotion_benefit_current: promoted,
                            has_vocation: true,
                            equipment: &[],
                            necklace_is_amulet_of_loss: false,
                        };
                        let raw = loss * (100 - i64::from(bless)) / 100;
                        assert_eq!(
                            death_experience_loss_with_bless(level, blessings, promoted, bless)?,
                            raw as u128
                        );
                        let expected = raw.min(experience);
                        let outcome =
                            calculate_pve_death_with_bless(&input, bless, &root, occurrence)?;
                        assert_eq!(
                            outcome.experience_lost.get(),
                            expected,
                            "level {level}, blessings {blessings}, promoted {promoted}, Bless {bless}"
                        );
                        assert_eq!(outcome.experience_after.get(), experience - expected);
                        if bless == 0 {
                            assert_eq!(calculate_pve_death(&input, &root, occurrence)?, outcome);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn retro_death_experience_uses_world_factors() -> Result<(), PveDeathError> {
        let level = 20;
        let experience = ExactI64::new(98_800);
        assert_eq!(
            death_experience_loss_with_world_rule(
                level,
                experience,
                1,
                false,
                0,
                DeathExperienceRule::RetroOpen
            )?,
            9_257,
        );
        assert_eq!(
            death_experience_loss_with_world_rule(
                level,
                experience,
                1,
                false,
                0,
                DeathExperienceRule::RetroHardcore
            )?,
            14_811,
        );
        assert_eq!(
            death_experience_loss_with_world_rule(
                level,
                experience,
                7,
                false,
                0,
                DeathExperienceRule::RetroOpen
            )?,
            4_940,
        );
        Ok(())
    }

    #[test]
    fn pve_death_loss_never_exceeds_experience_held() -> Result<(), PveDeathError> {
        let root = GameplayDecisionRoot::from_bytes([7; 32]);
        let occurrence = DecisionOccurrenceId::from_bytes([1; 16]);
        for (level, experience, expected) in [(1, 0, 0), (10, 1, 1), (24, 40, 40)] {
            let input = PveDeathInput::<u8> {
                level,
                total_experience: ExactI64::new(experience),
                regular_blessings: 0,
                promotion_benefit_current: false,
                has_vocation: true,
                equipment: &[],
                necklace_is_amulet_of_loss: false,
            };
            let outcome = calculate_pve_death_with_bless(&input, 12, &root, occurrence)?;
            assert_eq!(outcome.experience_lost.get(), expected);
            assert_eq!(outcome.experience_after.get(), 0);
        }
        Ok(())
    }
}
