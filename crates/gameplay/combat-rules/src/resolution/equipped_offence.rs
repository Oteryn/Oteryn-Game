//! PARITY-EQUIP-MODIFIERS-1: the critical hit and leech of the worn equipment, in Canary's
//! hundredths of a percent (10000 = 100%).

/// The roll range of a critical hit draw (`combat.cpp` `uniform_random(1, 10000)`).
pub const CRITICAL_ROLL_MIN: u64 = 1;
pub const CRITICAL_ROLL_MAX: u64 = 10_000;

/// Inclusive upper bound for a zero-based fatal hit draw.
pub const FATAL_ROLL_MAX: i64 = 10_000;

/// The worn equipment combat projection. Critical/leech skills use `[0, u16::MAX]`
/// as `Player::getSkillLevel` returns them; the other attributes retain their own units.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EquippedOffence {
    pub critical_chance: u16,
    pub critical_damage: u16,
    pub life_leech: u16,
    pub mana_leech: u16,
    /// Active weapon imbuement: element and percentage of physical attack damage.
    pub elemental_conversion:
        Option<(oteryn_gameplay_content::content::ProjectV2RangedElement, u8)>,
    /// Active Vibrancy percentage; installed into the player's condition owner.
    pub paralysis_deflection_percent: u8,
    /// EQMOD2: hundredths of a percent, before defence; extension hits never crit/leech.
    pub cleave: u64,
    /// Forge tiers of the equipped items.
    pub weapon_tier: u8,
    pub helmet_tier: u8,
    pub armor_tier: u8,
    pub legs_tier: u8,
    pub boots_tier: u8,
    /// Transient schedule and attacker-position decision for the current swing.
    pub exaltation_overload: bool,
    pub onslaught_bonus: u16,
    pub reflect_percent: u64,
    /// Physical reflection points; other elements receive only reflectpercentall.
    pub reflect_flat: u32,
    /// Flat ranged bonus at each exact axis distance, after the target's block.
    pub perfect_shot: std::collections::BTreeMap<u16, i64>,
}

impl EquippedOffence {
    /// Canary combat.cpp:942-979: replace the secondary component from the physical primary.
    pub fn convert_physical(
        &self,
        physical: i64,
        secondary: i64,
        element: oteryn_gameplay_content::content::ProjectV2RangedElement,
    ) -> Option<(
        i64,
        i64,
        oteryn_gameplay_content::content::ProjectV2RangedElement,
    )> {
        match self.elemental_conversion {
            Some((converted, percent)) if physical > 0 && percent <= 100 => Some((
                physical.checked_mul(i64::from(100 - percent))? / 100,
                physical.checked_mul(i64::from(percent))? / 100,
                converted,
            )),
            _ => Some((physical, secondary, element)),
        }
    }

    /// Global news 8421: intrinsic 5% chance and 10% extra damage, additive with
    /// equipment/imbuements. Keep the equipment projection itself equipment-only.
    /// Skill sums saturate at the existing u16 limit; rolls remain 1..=10000.
    #[must_use]
    pub const fn player_critical(&self) -> (u16, u16) {
        (
            self.critical_chance.saturating_add(500),
            self.critical_damage.saturating_add(1000),
        )
    }

    /// Clamp signed per-skill sums into the skill range.
    #[must_use]
    pub fn from_sums(
        critical_chance: i64,
        critical_damage: i64,
        life_leech: i64,
        mana_leech: i64,
    ) -> Self {
        let skill = |sum: i64| u16::try_from(sum.clamp(0, i64::from(u16::MAX))).unwrap_or(0);
        Self {
            critical_chance: skill(critical_chance),
            critical_damage: skill(critical_damage),
            life_leech: skill(life_leech),
            mana_leech: skill(mana_leech),
            ..Self::default()
        }
    }

    /// Player swings always draw: Global's intrinsic chance survives empty equipment.
    #[must_use]
    pub const fn rolls_critical(&self) -> bool {
        self.player_critical().0 != 0
    }

    /// The damage after a critical hit check (`Combat::applyExtensions`, `combat.cpp:2724-2735`):
    /// a roll at most the chance multiplies by `1 + bonus / 10000`, truncated.
    #[must_use]
    pub fn critical(&self, damage: u32, roll: u64) -> u32 {
        let (chance, extra) = self.player_critical();
        if roll > u64::from(chance) {
            return damage;
        }
        let multiplied = u64::from(damage) * (10_000 + u64::from(extra)) / 10_000;
        u32::try_from(multiplied).unwrap_or(u32::MAX)
    }

    /// Pinned Canary config.lua.dist:195-209, combat.cpp:2674-2681,2752-2756.
    /// Boots amplify the fatal chance, not critical chance or base damage. Roll 0..=9999.
    #[must_use]
    pub fn fatal(&self, damage: u32, roll: u64) -> u32 {
        if roll.saturating_mul(10_000) >= self.fatal_chance(self.onslaught_bonus) {
            return damage;
        }
        damage
            .saturating_add(u32::try_from((u64::from(damage) * 60 + 50) / 100).unwrap_or(u32::MAX))
    }

    pub fn fatal_chance(&self, bonus: u16) -> u64 {
        let weapon = u64::from(self.weapon_tier.min(10));
        let mut base = if weapon == 0 {
            0
        } else {
            5 * weapon * weapon + 40 * weapon + 5
        };
        let mut amplification = self.tier_amplification_bps();
        if self.exaltation_overload {
            base += 105;
            if self.boots_tier > 0 {
                amplification += 525;
            }
        }
        (base * (10_000 + amplification) + u64::from(bonus) * 10_000).min(100_000_000)
    }

    /// Crystal player.cpp:10424-10443 adds Wheel thousandths of a percentage point
    /// after amplifying the helmet chance with worn boots.
    #[must_use]
    pub fn helmet_momentum_succeeds(&self, roll: u64, wheel_momentum_milli: u64) -> bool {
        let amplified =
            helmet_momentum_bps(self.helmet_tier) * (10_000 + self.tier_amplification_bps());
        self.helmet_tier != 0
            && roll.saturating_mul(10_000)
                < amplified.saturating_add(wheel_momentum_milli.saturating_mul(1_000))
    }

    /// Compare the documented Ruse rate, including worn boots, with a uniform
    /// decision over the full u64 range. Keep fractional basis points after amplification.
    #[must_use]
    pub fn ruse_succeeds(&self, draw: u64) -> bool {
        self.ruse_with_bonus(draw, 0)
    }
    pub fn ruse_with_bonus(&self, draw: u64, bonus: u16) -> bool {
        const RUSE_BPS: [u64; 11] = [0, 50, 103, 162, 228, 300, 378, 462, 552, 648, 751];
        let base = RUSE_BPS
            .get(usize::from(self.armor_tier))
            .copied()
            .unwrap_or(0);
        let amplified = base * (10_000 + self.tier_amplification_bps()) + u64::from(bonus) * 10_000;
        u128::from(draw) * 100_000_000 < (u128::from(amplified) << 64)
    }

    /// Crystal uses the unrounded Transcendence chance for its permyriad draw.
    #[must_use]
    pub fn transcendence_succeeds(&self, roll: u64) -> bool {
        self.transcendence_with_bonus(roll, 0)
    }
    pub fn transcendence_with_bonus(&self, roll: u64, bonus: u16) -> bool {
        let t = u64::from(self.legs_tier.min(10));
        let base = if t == 0 {
            0
        } else {
            127 * t * t + 1070 * t + 73
        };
        roll.saturating_mul(1_000_000)
            < base * (10_000 + self.tier_amplification_bps()) + u64::from(bonus) * 1_000_000
    }

    fn tier_amplification_bps(&self) -> u64 {
        let tier = u64::from(self.boots_tier.min(10));
        if tier == 0 {
            0
        } else {
            40 * tier * tier + 170 * tier + 40
        }
    }

    /// Canary game.cpp:7962-7966: floor the percent of positive damage (ceil of
    /// its negative), add the flat, then cap at ceil(attacker maximum health / 100).
    /// Physical flat alone is melee range only; percent reflection works at any distance.
    #[must_use]
    pub fn reflected(&self, damage: u32, physical: bool, distance: u32, maximum: u64) -> u32 {
        let flat = if physical { self.reflect_flat } else { 0 };
        if physical && self.reflect_percent == 0 && distance >= 2 {
            return 0;
        }
        let percent = u128::from(damage) * u128::from(self.reflect_percent) / 10_000;
        u32::try_from((percent + u128::from(flat)).min(u128::from(maximum.div_ceil(100))))
            .unwrap_or(u32::MAX)
    }

    /// Canary game.cpp:8494-8526: axis matches add, a diagonal matches only once.
    #[must_use]
    pub fn perfect_damage(&self, dx: u32, dy: u32) -> i64 {
        let at = |d| {
            u16::try_from(d)
                .ok()
                .and_then(|d| self.perfect_shot.get(&d))
                .copied()
                .unwrap_or(0)
        };
        at(dx).saturating_add(if dx == dy { 0 } else { at(dy) })
    }
}

/// Base helmet chance in hundredths of a percent. Crystal config.lua.dist:223-225
/// matches the TibiaWiki Exaltation Forge table, including 4.05% at tier 2.
#[must_use]
pub fn helmet_momentum_bps(tier: u8) -> u64 {
    let tier = u64::from(tier);
    if tier == 0 {
        0
    } else {
        5 * tier * tier + 190 * tier + 5
    }
}

/// A single target's pre-overkill damage contribution to leech (10000 = 100%).
/// Global reference: Formulae oldid=1205374; ordinary AoE is shared equally by
/// its qualified target count, with a ceiling for each target's contribution.
#[must_use]
pub fn leech_amount(damage: u32, skill: u16) -> u32 {
    leech_amount_for_targets(damage, skill, 1)
}

/// Calculate one contribution, not an entire area's sum. The caller preserves
/// pre-HP-cap, pre-Damage-Prey damage and supplies the appropriate target group.
/// Zero-damage targets may still count in that group; they restore nothing.
/// Keep the existing per-hit damage cap for out-of-range (>100%) skill totals.
#[must_use]
pub fn leech_amount_for_targets(damage: u32, skill: u16, affected: usize) -> u32 {
    if affected == 0 || damage == 0 || skill == 0 {
        return 0;
    }
    let targets = affected as u128;
    let numerator = u128::from(damage) * u128::from(skill) * (targets + 9);
    let denominator = 100_000 * targets;
    u32::try_from(numerator.div_ceil(denominator).min(u128::from(damage))).unwrap_or(damage)
}

/// Canary weapons.cpp:541-561: two neighbours flank the target, never the attacker.
#[must_use]
pub fn cleave_tiles(from: (i32, i32), target: (i32, i32)) -> Option<[(i32, i32); 2]> {
    let (x, y) = target;
    if from == target {
        return None;
    }
    Some(if x == from.0 {
        [(x.checked_add(1)?, y), (x.checked_sub(1)?, y)]
    } else if y == from.1 {
        [(x, y.checked_add(1)?), (x, y.checked_sub(1)?)]
    } else {
        [
            (x.checked_add(if x > from.0 { -1 } else { 1 })?, y),
            (x, y.checked_add(if y > from.1 { -1 } else { 1 })?),
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exaltation_overload_applies_both_additions_before_multiplying_onslaught() {
        let mut offence = EquippedOffence {
            weapon_tier: 5,
            boots_tier: 5,
            exaltation_overload: true,
            ..EquippedOffence::default()
        };
        // Global: 4.35% * 1.2415 = 5.400525%.
        assert_eq!(offence.fatal(100, 540), 160);
        assert_eq!(offence.fatal(100, 541), 100);
        offence.exaltation_overload = false;
        assert_eq!(offence.fatal(100, 540), 100);
    }

    #[test]
    fn exaltation_overload_uses_documented_tier_zero_chance() {
        let offence = EquippedOffence {
            exaltation_overload: true,
            ..EquippedOffence::default()
        };
        // With neither gear bonus, Global lists a tier-zero chance of 1.05%.
        assert_eq!(offence.fatal(100, 104), 160);
        assert_eq!(offence.fatal(100, 105), 100);
    }

    #[test]
    fn ruse_roll_uses_amplified_armor_chance() {
        let mut offence = EquippedOffence {
            armor_tier: 6,
            ..EquippedOffence::default()
        };
        let boundary = |scaled_bps: u128| ((scaled_bps << 64).div_ceil(100_000_000)) as u64;
        let base = boundary(378 * 10_000);
        assert!(offence.ruse_succeeds(base - 1));
        assert!(!offence.ruse_succeeds(base));
        offence.boots_tier = 3;
        let amplified = boundary(378 * 10_910);
        assert!(offence.ruse_succeeds(amplified - 1));
        assert!(!offence.ruse_succeeds(amplified));
        offence.armor_tier = 0;
        assert!(!offence.ruse_succeeds(0));
    }

    #[test]
    fn transcendence_roll_uses_amplified_legs_chance() {
        let mut offence = EquippedOffence {
            legs_tier: 6,
            ..EquippedOffence::default()
        };
        assert!(offence.transcendence_succeeds(110));
        assert!(!offence.transcendence_succeeds(111));
        offence.boots_tier = 3;
        assert!(offence.transcendence_succeeds(120));
        assert!(!offence.transcendence_succeeds(121));
        offence.legs_tier = 0;
        assert!(!offence.transcendence_succeeds(0));
    }

    #[test]
    fn helmet_momentum_roll_uses_the_tier_chance_and_worn_boots_amplification() {
        let mut offence = EquippedOffence {
            helmet_tier: 2,
            ..EquippedOffence::default()
        };
        assert_eq!(helmet_momentum_bps(2), 405);
        assert!(offence.helmet_momentum_succeeds(404, 0));
        assert!(!offence.helmet_momentum_succeeds(405, 0));
        offence.boots_tier = 1;
        assert!(offence.helmet_momentum_succeeds(415, 0));
        assert!(!offence.helmet_momentum_succeeds(416, 0));
        offence.boots_tier = 2;
        assert!(offence.helmet_momentum_succeeds(459, 330));
        assert!(!offence.helmet_momentum_succeeds(460, 330));
        offence.helmet_tier = 0;
        assert!(!offence.helmet_momentum_succeeds(0, 0));
        assert!(!offence.helmet_momentum_succeeds(0, 330));
    }

    #[test]
    fn onslaught_roll_matches_donor_draw() {
        let offence = EquippedOffence {
            weapon_tier: 1,
            ..EquippedOffence::default()
        };
        let rolls = 0..=FATAL_ROLL_MAX as u64;
        let hits = rolls
            .clone()
            .filter(|&roll| offence.fatal(100, roll) == 160);
        assert_eq!((hits.count(), rolls.count()), (50, 10_001));
    }

    #[test]
    fn amplification_roll_matches_published_chance() {
        let offence = EquippedOffence {
            weapon_tier: 1,
            boots_tier: 1,
            ..EquippedOffence::default()
        };
        let rolls = 0..=FATAL_ROLL_MAX as u64;
        let hits = rolls
            .clone()
            .filter(|&roll| offence.fatal(100, roll) == 160);
        // 0.50% × 1.025 gives a strict cutoff of 51.25 on the zero-based roll.
        assert_eq!((hits.count(), rolls.count()), (52, 10_001));
    }

    #[test]
    fn eqmod2_reflection_flat_range_percent_floor_and_health_cap() {
        let mut offence = EquippedOffence {
            reflect_flat: 5,
            ..EquippedOffence::default()
        };
        assert_eq!(offence.reflected(100, true, 1, 1000), 5);
        assert_eq!(offence.reflected(100, true, 2, 1000), 0);
        assert_eq!(offence.reflected(100, false, 1, 1000), 0);
        offence.reflect_percent = 1250;
        assert_eq!(offence.reflected(15, false, 8, 1000), 1);
        assert_eq!(offence.reflected(100, true, 8, 1050), 11);
        assert_eq!(offence.reflected(0, true, 1, 1000), 5);
    }

    #[test]
    fn eqmod2_perfect_shot_counts_axis_matches_once_on_a_diagonal() {
        let offence = EquippedOffence {
            perfect_shot: [(3, 20), (4, 30)].into(),
            ..EquippedOffence::default()
        };
        assert_eq!(offence.perfect_damage(3, 3), 20);
        assert_eq!(offence.perfect_damage(3, 4), 50);
        assert_eq!(offence.perfect_damage(2, 3), 20);
        assert_eq!(offence.perfect_damage(2, 2), 0);
    }

    #[test]
    fn eqmod2_cleave_flanks_cardinal_and_diagonal_targets() {
        assert_eq!(cleave_tiles((0, 0), (1, 0)), Some([(1, 1), (1, -1)]));
        assert_eq!(cleave_tiles((0, 0), (0, -1)), Some([(1, -1), (-1, -1)]));
        assert_eq!(cleave_tiles((0, 0), (1, 1)), Some([(0, 1), (1, 0)]));
        assert_eq!(cleave_tiles((0, 0), (-1, -1)), Some([(0, -1), (-1, 0)]));
        assert_eq!(cleave_tiles((0, 0), (0, 0)), None);
        assert_eq!(cleave_tiles((i32::MAX, 0), (i32::MAX, 1)), None);
    }

    #[test]
    fn eqmod2_boots_amplify_fatal_chance_after_critical_damage() {
        let mut offence = EquippedOffence {
            weapon_tier: 1,
            ..EquippedOffence::default()
        };
        assert_eq!(offence.fatal(11, 49), 18);
        assert_eq!(offence.fatal(11, 50), 11);
        offence.boots_tier = 1; // 0.5% * 1.025 = 0.5125%.
        assert_eq!(offence.fatal(11, 51), 18);
        assert_eq!(offence.fatal(11, 52), 11);
        offence.weapon_tier = 0;
        assert_eq!(offence.fatal(11, 0), 11);
    }

    #[test]
    fn sums_clamp_to_the_skill_range() {
        let offence = EquippedOffence::from_sums(-5, 70_000, 600, 0);
        assert_eq!(
            offence,
            EquippedOffence {
                critical_chance: 0,
                critical_damage: u16::MAX,
                life_leech: 600,
                mana_leech: 0,
                ..EquippedOffence::default()
            }
        );
        assert!(
            offence.rolls_critical(),
            "the player retains the intrinsic chance"
        );
    }

    #[test]
    fn a_roll_at_most_the_chance_multiplies_the_damage() {
        let offence = EquippedOffence {
            critical_chance: 500,
            critical_damage: 2500,
            ..EquippedOffence::default()
        };
        assert_eq!(offence.critical(40, 1000), 54, "the boundary roll is a hit");
        assert_eq!(offence.critical(40, 1), 54);
        assert_eq!(offence.critical(40, 1001), 40);
        assert_eq!(offence.critical(41, 1), 55, "the product is truncated");
        assert_eq!(EquippedOffence::default().critical(40, 1), 44);
    }

    #[test]
    fn global_critical_baseline_item_strike_and_skill_cap_compose_once() {
        let base = EquippedOffence::default();
        assert_eq!(base.player_critical(), (500, 1000));
        assert_eq!(base.critical(100, 500), 110);
        assert_eq!(base.critical(100, 501), 100);
        let item = EquippedOffence::from_sums(700, 2500, 0, 0);
        assert_eq!(item.player_critical(), (1200, 3500));
        // Powerful Strike's accepted catalogue constants stay 5% / 40%.
        let strike = EquippedOffence::from_sums(500, 4000, 0, 0);
        assert_eq!(strike.player_critical(), (1000, 5000));
        assert_eq!(strike.critical(100, 1000), 150);
        let capped = EquippedOffence::from_sums(i64::MAX, i64::MAX, 0, 0);
        assert_eq!(capped.player_critical(), (u16::MAX, u16::MAX));
        assert_eq!(capped.critical(10_000, 10_000), 75_535);
        assert_eq!(capped.critical(u32::MAX, 1), u32::MAX);
    }

    #[test]
    fn powerful_strike_catalogue_keeps_global_five_percent_forty_percent()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../rulesets/items/imbuements/catalogue.json"
        ))?;
        let strike = catalogue["definitions"]
            .as_array()
            .and_then(|definitions| definitions.iter().find(|d| d["name"] == "Strike"))
            .ok_or("accepted Strike definition")?;
        let powerful = strike["tiers"]
            .as_array()
            .and_then(|tiers| tiers.iter().find(|tier| tier["tier"] == 3))
            .ok_or("accepted Powerful Strike")?;
        assert_eq!(powerful["effect"]["chance_bps"], 500);
        assert_eq!(powerful["effect"]["extra_damage_bps"], 4000);
        Ok(())
    }

    #[test]
    fn global_leech_known_aoe_examples_and_individual_ceiling() {
        assert_eq!(4 * leech_amount_for_targets(679, 5300, 4), 468);
        assert_eq!(4 * leech_amount_for_targets(679, 5275, 4), 468);
        assert_eq!(leech_amount_for_targets(100, 800, 2), 5);
        assert_eq!(leech_amount_for_targets(300, 800, 2), 14);
        assert_eq!(leech_amount_for_targets(1000, 1600, 2), 88);
        assert_eq!(leech_amount_for_targets(1000, 1760, 2), 97);
        assert_eq!(
            [757, 759, 754].map(|damage| leech_amount_for_targets(damage, 1000, 3)),
            [31; 3]
        );
        assert_eq!(
            [757, 759, 754].map(|damage| leech_amount_for_targets(damage, 500, 3)),
            [16; 3]
        );
    }

    #[test]
    fn global_leech_two_beam_groups_match_the_recorded_example() {
        // The 18% skill is an explicit modelling assumption from research R3.
        let central = 2 * leech_amount_for_targets(2086, 1800, 2);
        let sides = 6 * leech_amount_for_targets(1621, 1800, 6);
        assert_eq!((central, sides, central + sides), (414, 438, 852));
        assert_eq!(
            2 * leech_amount_for_targets(2086, 1800, 8)
                + 6 * leech_amount_for_targets(1621, 1800, 8),
            538
        );
    }

    #[test]
    fn global_leech_integer_bounds_and_zero_inputs() {
        assert_eq!(leech_amount_for_targets(100, 1600, 0), 0);
        assert_eq!(leech_amount_for_targets(0, 1600, 8), 0);
        assert_eq!(leech_amount_for_targets(100, 0, 8), 0);
        assert_eq!(leech_amount_for_targets(u32::MAX, u16::MAX, 1), u32::MAX);
        assert!(leech_amount_for_targets(u32::MAX, u16::MAX, usize::MAX) > 0);
        for targets in 1..=256 {
            for damage in [1, 29, 100, 679, 1000, u32::MAX] {
                let amount = leech_amount_for_targets(damage, 1600, targets);
                assert!((1..=damage).contains(&amount));
                assert!(
                    amount
                        <= leech_amount_for_targets(damage, 1600, targets.saturating_sub(1).max(1))
                );
            }
        }
    }

    #[test]
    fn leech_global_nonzero_fraction_rounds_up() {
        assert_eq!(
            leech_amount(24, 200),
            1,
            "Global leech keeps a fractional contribution"
        );
        assert_eq!(leech_amount(1, 1), 1, "smallest positive skill and damage");
        assert_eq!(leech_amount(0, 200), 0);
        assert_eq!(leech_amount(100, 0), 0);
    }

    #[test]
    fn leech_ceiling_keeps_existing_extreme_skill_cap() {
        assert_eq!(leech_amount(100, 1800), 18);
        assert_eq!(leech_amount(25, 200), 1);
        assert_eq!(leech_amount(24, 200), 1);
        assert_eq!(leech_amount(10, u16::MAX), 10);
        assert_eq!(leech_amount(0, 1800), 0);
    }
}

#[test]
fn dated_overload_adds_chances_without_tiered_gear() {
    let offence = EquippedOffence {
        onslaught_bonus: 400,
        ..Default::default()
    };
    assert_eq!(offence.fatal(100, 399), 160);
    assert_eq!(offence.fatal(100, 400), 100);
    assert!(offence.ruse_with_bonus(0, 400));
    assert!(!offence.ruse_with_bonus(u64::MAX, 400));
    assert!(offence.transcendence_with_bonus(149, 150));
    assert!(!offence.transcendence_with_bonus(150, 150));
}
