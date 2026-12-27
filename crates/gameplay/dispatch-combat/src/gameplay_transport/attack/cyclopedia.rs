//! P12c: capture the same equipment and live skills that the production combat path consumes.
//! No observation authorizes combat. Failure to refresh this read model never fails a swing.

pub mod augments;

use crate::combat_attack::{AttackConstants, FightMode};
use crate::gameplay_transport::attack::ranged;
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_combat_rules::resolution::SwingWeapon;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_combat_rules::resolution::player_defence::player_defence_bounds;
use oteryn_gameplay_content::content::spell_data::formula::level_base_damage_healing;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::momentum::{
    amplification_ppm, momentum_ppm,
};
use oteryn_gameplay_progression::wheel_effects::{BattleInstinctBonuses, WheelRuntimeEffects};
use oteryn_protocol_oteryn::cyclopedia_character::TabWireError;
use oteryn_protocol_oteryn::cyclopedia_character::combat::{CombatStat as Stat, CombatStats};
use tokio::sync::{Mutex, MutexGuard};

#[allow(clippy::result_unit_err)]
pub async fn lock_combat_observation<'a, R, S>(
    runtime: &'a Mutex<R>,
    states: &'a Mutex<S>,
    requested: bool,
) -> Result<(MutexGuard<'a, R>, MutexGuard<'a, S>), ()> {
    let observe = async {
        loop {
            {
                let runtime = runtime.lock().await;
                if let Ok(states) = states.try_lock() {
                    return Ok((runtime, states));
                }
            }
            if !requested {
                return Err(());
            }
            // Wait without the runtime guard, then take a coherent observation in the
            // ordinary runtime -> spell state lock order.
            drop(states.lock().await);
        }
    };
    if requested {
        tokio::time::timeout(
            oteryn_gameplay_dispatch_core::gameplay_transport::COMMAND_HOLDER_WINDOW,
            observe,
        )
        .await
        .map_err(|_| ())?
    } else {
        observe.await
    }
}

/// A page that raced another owner is not refused: its command parks and repeats, as it does
/// after a busy holder. A periodic refresh is skipped; the next one shows the same state.
pub fn raced(requested: bool) {
    if requested {
        oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(
            crate::durability::HolderBusy::deadline(),
        );
    }
}

pub struct Observation<'a> {
    pub state: &'a PlayerSpellState,
    pub now_micros: u64,
    pub mode: FightMode,
    pub weapon: SwingWeapon,
    pub ranged: Option<&'a ranged::RangedLoadout>,
    pub equipment_only: &'a EquippedOffence,
    pub offence: &'a EquippedOffence,
    pub wheel: Option<&'a WheelRuntimeEffects>,
    pub battle_instinct: BattleInstinctBonuses,
    pub skill_bonuses: [u32; 8],
    pub mantra: u32,
}

impl Observation<'_> {
    pub fn skill(&self, index: usize) -> Option<u32> {
        self.state
            .live_skill(index, self.now_micros)
            .map(|value| value.saturating_add(self.skill_bonuses[index]))
    }

    pub fn offence(&self, out: &mut CombatStats) -> Result<(), TabWireError> {
        let (chance, damage) = self.offence.player_critical();
        let (base_chance, base_damage) = EquippedOffence::default().player_critical();
        let mut life = self.offence.life_leech;
        let mut mana = self.offence.mana_leech;
        if let Some(wheel) = self.wheel {
            life = life.saturating_add(
                u16::try_from(wheel.life_leech_hundredths_percent).unwrap_or(u16::MAX),
            );
            mana = mana.saturating_add(
                u16::try_from(wheel.mana_leech_hundredths_percent).unwrap_or(u16::MAX),
            );
            out.set(
                Stat::LifeLeechWheel,
                i64::from(wheel.life_leech_hundredths_percent) * 100,
            )?;
            out.set(
                Stat::ManaLeechWheel,
                i64::from(wheel.mana_leech_hundredths_percent) * 100,
            )?;
        }
        for (key, value) in [
            (Stat::CriticalChance, chance),
            (Stat::CriticalChanceBase, base_chance),
            (Stat::CriticalDamage, damage),
            (Stat::CriticalDamageBase, base_damage),
            (Stat::LifeLeech, life),
            (Stat::ManaLeech, mana),
            (
                Stat::CriticalChanceEquipment,
                self.equipment_only.critical_chance,
            ),
            (
                Stat::CriticalDamageEquipment,
                self.equipment_only.critical_damage,
            ),
            (Stat::LifeLeechEquipment, self.equipment_only.life_leech),
            (Stat::ManaLeechEquipment, self.equipment_only.mana_leech),
        ] {
            out.set(key, i64::from(value) * 100)?;
        }
        for (key, total, equipment) in [
            (
                Stat::CriticalChanceImbuement,
                self.offence.critical_chance,
                self.equipment_only.critical_chance,
            ),
            (
                Stat::CriticalDamageImbuement,
                self.offence.critical_damage,
                self.equipment_only.critical_damage,
            ),
            (
                Stat::LifeLeechImbuement,
                self.offence.life_leech,
                self.equipment_only.life_leech,
            ),
            (
                Stat::ManaLeechImbuement,
                self.offence.mana_leech,
                self.equipment_only.mana_leech,
            ),
        ] {
            out.set(key, (i64::from(total) - i64::from(equipment)) * 100)?;
        }
        let (base, total) = onslaught_ppm(self.offence.weapon_tier, self.offence.boots_tier);
        out.set(Stat::Onslaught, total)?;
        out.set(Stat::OnslaughtEquipment, base)?;
        out.set(Stat::OnslaughtAmplification, total - base)?;
        out.set(
            Stat::Cleave,
            i64::try_from(self.offence.cleave)
                .ok()
                .and_then(|n| n.checked_mul(100))
                .ok_or(TabWireError)?,
        )?;
        for (range, key) in (1_u16..=7).zip([
            Stat::PerfectShot1,
            Stat::PerfectShot2,
            Stat::PerfectShot3,
            Stat::PerfectShot4,
            Stat::PerfectShot5,
            Stat::PerfectShot6,
            Stat::PerfectShot7,
        ]) {
            out.set(
                key,
                self.offence.perfect_shot.get(&range).copied().unwrap_or(0),
            )?;
        }
        out.set(
            Stat::FlatDamageHealing,
            level_base_damage_healing(self.state.character_facts().level),
        )?;
        self.weapon(out)
    }

    pub fn weapon(&self, out: &mut CombatStats) -> Result<(), TabWireError> {
        let flat = level_base_damage_healing(self.state.character_facts().level);
        if let Some(loadout) = self.ranged {
            match loadout.damage {
                ranged::RangedDamage::Magic { element, .. } => {
                    out.set(Stat::AttackElement, element_id(element))?;
                    // Crystal's wand display reads maxHitChance, not the actual damage
                    // bounds. That value is not admitted as a native wand combat stat.
                }
                ranged::RangedDamage::Distance {
                    attack,
                    launcher_attack,
                    elemental_attack,
                    element,
                    cap,
                    chance,
                    launcher_bonus,
                } => {
                    let total = attack
                        .checked_add(launcher_attack)
                        .and_then(|total| total.checked_add(elemental_attack))
                        .ok_or(TabWireError)?;
                    out.set(Stat::AttackEquipment, i64::from(total))?;
                    out.set(Stat::AttackSkillId, 7)?;
                    out.set(Stat::AttackElement, 0)?;
                    out.set(Stat::ConvertedElement, element_id(element))?;
                    out.set(
                        Stat::ConvertedDamage,
                        if total == 0 {
                            0
                        } else {
                            i64::from(elemental_attack) * 1_000_000 / i64::from(total)
                        },
                    )?;
                    if let Some(skill) = self.skill(4) {
                        // Crystal protocolgame.cpp:5076-5085 reports the donor display formula.
                        let (total_attack, raw_attack) =
                            attack_totals(flat, total, skill, self.mode);
                        out.set(Stat::AttackTotal, total_attack)?;
                        out.set(Stat::AttackFightMode, total_attack - raw_attack)?;
                        out.set(Stat::AttackSkill, attack_skill(total, skill))?;
                        for (range, key) in (1..=7).zip([
                            Stat::Accuracy1,
                            Stat::Accuracy2,
                            Stat::Accuracy3,
                            Stat::Accuracy4,
                            Stat::Accuracy5,
                            Stat::Accuracy6,
                            Stat::Accuracy7,
                        ]) {
                            if range <= u32::from(loadout.range) {
                                let value =
                                    oteryn_gameplay_combat_rules::attack::ranged::shot_hit_chance(
                                        u32::from(cap),
                                        u32::try_from(chance).ok(),
                                        Some(i32::from(launcher_bonus)),
                                        range,
                                        skill,
                                    )
                                    .ok_or(TabWireError)?;
                                out.set(key, i64::from(value) * 10_000)?;
                            }
                        }
                    }
                }
            }
        } else {
            let constants = AttackConstants::checked_in().ok_or(TabWireError)?;
            let attack = self.weapon.attack(constants.fist.attack);
            let (id, skill_index, physical_attack) = match self.weapon {
                SwingWeapon::Fists => (11, 0, constants.fist.attack),
                SwingWeapon::Melee { skill, attack, .. } => (
                    match skill.index() {
                        1 => 9,
                        2 => 8,
                        3 => 10,
                        _ => 11,
                    },
                    skill.index(),
                    attack,
                ),
            };
            out.set(Stat::AttackEquipment, i64::from(attack))?;
            out.set(Stat::AttackSkillId, id)?;
            out.set(Stat::AttackElement, 0)?;
            if let SwingWeapon::Melee {
                attack: physical,
                elemental: Some((elemental, element)),
                ..
            } = self.weapon
            {
                out.set(Stat::ConvertedElement, element_id(element))?;
                // Crystal displays a conversion fraction only for mixed melee weapons.
                let converted = if physical == 0 {
                    0
                } else {
                    i64::from(elemental) * 1_000_000 / i64::from(attack)
                };
                out.set(Stat::ConvertedDamage, converted)?;
            }
            if let Some(skill) = self.skill(skill_index) {
                // Crystal protocolgame.cpp:5114-5126,5142-5154 reports these display values.
                let (total_attack, raw_attack) = attack_totals(flat, attack, skill, self.mode);
                out.set(Stat::AttackTotal, total_attack)?;
                out.set(Stat::AttackFightMode, total_attack - raw_attack)?;
                out.set(Stat::AttackSkill, attack_skill(physical_attack, skill))?;
            }
        }
        Ok(())
    }

    pub fn defence(&self, out: &mut CombatStats) -> Result<(), TabWireError> {
        out.set(
            Stat::PhysicalReflection,
            i64::from(self.offence.reflect_flat),
        )?;
        out.set(Stat::Armor, i64::from(self.state.equipped_armor()))?;
        out.set(Stat::Mantra, i64::from(self.mantra))?;
        out.set(Stat::DefenceSkillId, 6)?;
        if let Some(wheel) = self.wheel {
            // Crystal 201189f player_wheel.cpp:2779 exposes the active Wheel aggregate.
            // `gem_value_milli` is thousandths of percent; the wire uses ppm of 100%.
            let dodge = wheel.gem_value_milli("dodge", "").max(0) * 10;
            out.set(Stat::Dodge, dodge)?;
            out.set(Stat::DodgeWheel, dodge)?;
            out.set(
                Stat::MitigationWheel,
                i64::from(wheel.mitigation_milli_percent) * 10,
            )?;
        }
        if let Some(percent) = self.state.player_mitigation_percent(self.now_micros) {
            let ppm = f64::from(percent) * 10_000.0;
            if ppm.is_finite() && (0.0..=i64::MAX as f64).contains(&ppm) {
                out.set(Stat::Mitigation, ppm.trunc() as i64)?;
            }
        }
        // Incoming defence adds the current Battle Instinct census to the live skill.
        // Attack-only proficiency adjustments must not inflate this read model.
        if let Some(skill) = self
            .state
            .live_skill(5, self.now_micros)
            .and_then(|skill| skill.checked_add(self.battle_instinct.shielding))
        {
            out.set(Stat::ShieldingSkill, i64::from(skill))?;
        }
        if let Some(hand) = self.state.blocking_defence() {
            out.set(Stat::DefenceEquipment, i64::from(hand.value))?;
            let constants = AttackConstants::checked_in().ok_or(TabWireError)?;
            let skill = match hand.skill_index {
                Some(index) => self
                    .state
                    .swing_skills(index, self.now_micros)
                    .map(|skills| skills.map_or(constants.starting_skill, |skills| skills.attack)),
                None => Some(0),
            };
            let bonus = match hand.skill_index {
                Some(1..=3) => self.battle_instinct.melee,
                Some(5) => self.battle_instinct.shielding,
                _ => 0,
            };
            if let Some(skill) = skill.and_then(|skill| skill.checked_add(bonus)) {
                // getDefense(true) reports the mode's post-swing factor (player.cpp:722-740).
                if let Some((_, value)) =
                    player_defence_bounds(constants, hand, skill, self.mode, true)
                {
                    out.set(Stat::DefenceTotal, i64::from(value))?;
                }
            }
        }
        Ok(())
    }

    pub fn misc(&self, out: &mut CombatStats) -> Result<(), TabWireError> {
        let (total, wheel) =
            momentum_ppm(self.offence, self.state.wheel_effects_at(self.now_micros));
        if total > 0 || self.wheel.is_some() {
            out.set(Stat::Momentum, total)?;
        }
        if self.wheel.is_some() {
            out.set(Stat::MomentumWheel, wheel)?;
        }
        Ok(())
    }
}

/// Crystal `item.cpp:194-204,230-240`, `config.lua.dist:219-221,232-234` and
/// `protocolgame.cpp:10441-10474`; exactly the chance the existing `fatal` owner consumes.
pub fn onslaught_ppm(weapon_tier: u8, boots_tier: u8) -> (i64, i64) {
    if weapon_tier == 0 {
        return (0, 0);
    }
    let tier = i64::from(weapon_tier.min(10));
    let base = (5 * tier * tier + 40 * tier + 5) * 100;
    (
        base,
        base * (1_000_000 + amplification_ppm(boots_tier)) / 1_000_000,
    )
}

/// Crystal 201189f8 player.cpp:542-576: (attackTotal, attackRawTotal).
pub fn attack_totals(flat: i64, equipment: u32, skill: u32, mode: FightMode) -> (i64, i64) {
    let factor: f32 = match mode {
        FightMode::Offensive => 1.2,
        FightMode::Balanced => 1.0,
        FightMode::Defensive => 0.6,
    };
    let fight = f64::from((factor * equipment as f32).floor());
    let skill_factor = f64::from(skill.saturating_add(4)) / 28.0;
    (
        (flat as f64 + fight * skill_factor) as i64,
        (flat as f64 + f64::from(equipment) * skill_factor) as i64,
    )
}

/// Crystal 201189f8 player.cpp:427-431 and :467-469.
pub fn attack_skill(weapon_attack: u32, skill: u32) -> i64 {
    let attack = f64::from(weapon_attack);
    (attack * (f64::from(skill.saturating_add(4)) / 28.0) - attack) as i64
}

/// Crystal `utils_definitions.hpp:36-50` (Cipbia element ids).
pub fn element_id(element: crate::content::ProjectV2RangedElement) -> i64 {
    use crate::content::ProjectV2RangedElement as Element;
    match element {
        Element::Physical => 0,
        Element::Fire => 1,
        Element::Earth => 2,
        Element::Energy => 3,
        Element::Ice => 4,
        Element::Death => 6,
    }
}

pub fn vocation_key(vocation: crate::spell::Vocation) -> &'static str {
    use crate::spell::Vocation as V;
    match vocation {
        V::None => "none",
        V::Druid => "druid",
        V::ElderDruid => "elder_druid",
        V::Sorcerer => "sorcerer",
        V::MasterSorcerer => "master_sorcerer",
        V::Knight => "knight",
        V::EliteKnight => "elite_knight",
        V::Paladin => "paladin",
        V::RoyalPaladin => "royal_paladin",
        V::Monk => "monk",
        V::ExaltedMonk => "exalted_monk",
    }
}
