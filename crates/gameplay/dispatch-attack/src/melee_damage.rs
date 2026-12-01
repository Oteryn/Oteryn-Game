use crate::SwingWeapon;
use crate::combat_attack::{AttackConstants, player_fist_formula, player_melee_formula};
use crate::content::ProjectV2RangedElement;
use oteryn_gameplay_combat_rules::attack::formulas::player_monk_formula;
use oteryn_gameplay_combat_rules::resolution::{
    creature_melee_mitigation, creature_physical_resistance,
};
use oteryn_gameplay_progression::hit_training::HitBlock;

/// Crystal 201189f8 weapons.cpp:348-370 applies cleave to each truncated weapon component.
pub fn split(
    weapon: SwingWeapon,
    damage: i64,
    cleave_bps: Option<u64>,
) -> Option<(i64, i64, ProjectV2RangedElement)> {
    let (physical, secondary, element) = weapon.split_damage(damage)?;
    let Some(cleave) = cleave_bps else {
        return Some((physical, secondary, element));
    };
    let scale = |component| {
        i64::try_from(i128::from(component) * i128::from(cleave) / 10_000).unwrap_or(i64::MAX)
    };
    Some((scale(physical), scale(secondary), element))
}

pub fn apply_wheel_leech(
    offence: &mut oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
    wheel: &oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects,
) {
    offence.life_leech = offence
        .life_leech
        .saturating_add(u16::try_from(wheel.life_leech_hundredths_percent).unwrap_or(u16::MAX));
    offence.mana_leech = offence
        .mana_leech
        .saturating_add(u16::try_from(wheel.mana_leech_hundredths_percent).unwrap_or(u16::MAX));
}

pub fn player_melee_after_defence(
    damage: i64,
    protection: impl IntoIterator<Item = crate::content::ReferenceRationalPercent>,
    armor: impl FnOnce(i64) -> Option<i64>,
) -> Option<i64> {
    let protected = protection.into_iter().try_fold(damage, |damage, percent| {
        percent.validate().ok()?;
        let denominator = 100 * i128::from(percent.denominator);
        let reduction = i128::from(percent.numerator).clamp(-denominator, denominator);
        let remaining = i128::from(damage).checked_mul(denominator - reduction)? / denominator;
        i64::try_from(remaining).ok()
    })?;
    armor(protected)
}

/// Training observes the defence or armor block before the creature's mitigation.
pub fn creature_melee_damage(
    policy: &oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicy,
    damage: i64,
    blocked: bool,
    armor: u32,
    reduce: impl Fn(i64, bool, u32) -> Option<(i64, HitBlock)>,
) -> Option<(HitBlock, i64)> {
    let (defended, defence_block) = reduce(damage, blocked, 0)?;
    if defended == 0 {
        return Some((defence_block, 0));
    }
    let resisted = creature_physical_resistance(policy, defended)?;
    let (armored, armor_block) = reduce(resisted, false, armor)?;
    let landed = creature_melee_mitigation(policy, armored)?;
    Some((armor_block, landed))
}

pub fn melee_swing_formula(
    constants: &AttackConstants,
    vocation: crate::spell::Vocation,
    weapon: SwingWeapon,
) -> (crate::spell::formula::Formula, u32, &'static str) {
    let (mut formula, revision) = if matches!(
        vocation,
        crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
    ) {
        (player_monk_formula(constants), "formula:player-monk")
    } else {
        match weapon {
            SwingWeapon::Fists => (player_fist_formula(constants), "formula:player-fist"),
            SwingWeapon::Melee { .. } => (player_melee_formula(constants), "formula:player-melee"),
        }
    };
    if matches!(
        weapon,
        SwingWeapon::Melee {
            attack: 0,
            elemental: Some(_),
            ..
        }
    ) {
        formula.minimum = crate::spell::formula::Expression::Const(0.0);
    }
    (formula, weapon.attack(constants.fist.attack), revision)
}

pub fn scale_outgoing(value: i64, retained: i32) -> Option<i64> {
    value
        .checked_mul(i64::from(retained))
        .map(|value| value / 100)
        .filter(|value| *value >= 0)
}

pub fn pvp_swing_components(
    (physical, secondary, element): (i64, i64, crate::content::ProjectV2RangedElement),
    black: bool,
    retained: i32,
) -> Option<(i64, i64, crate::content::ProjectV2RangedElement)> {
    let scale = |value| {
        let half = oteryn_gameplay_combat_rules::pvp::pvp_damage(u32::try_from(value).ok()?, black);
        scale_outgoing(i64::from(half), retained)
    };
    Some((scale(physical)?, scale(secondary)?, element))
}

// Native health callbacks change only primary; Cruelty scales each component
// before the shared Wheel owner. Keep both results through elemental conversion.
pub fn finish_melee_components(
    parts: [i64; 2],
    health_primary: impl FnOnce(i64) -> Option<i64>,
    cruelty_drain: Option<u64>,
    finish: impl FnOnce(i64, i64) -> Option<(i64, i64)>,
) -> Option<[i64; 2]> {
    let primary = crate::cruelty_health_component(health_primary(parts[0])?, cruelty_drain)?;
    let secondary = crate::cruelty_health_component(parts[1], cruelty_drain)?;
    // A zero Cruelty result exits Game's HP path before Wheel can add damage.
    if cruelty_drain.is_some() && primary == 0 && secondary == 0 {
        return None;
    }
    let (primary, secondary) = finish(primary, secondary)?;
    Some([primary, secondary])
}

pub fn boost_attack_components(parts: [i64; 2], prey: u8, talisman: u16) -> [i64; 2] {
    parts.map(|part| crate::spell::magnitude_owner::boost_creature_damage(part, prey, talisman))
}

pub fn elite_attack_components(parts: [i64; 2], elite: bool) -> [i64; 2] {
    if elite {
        parts.map(|part| part / 2)
    } else {
        parts
    }
}

// Creature health is consumed in component order on a lethal hit.
pub fn reported_primary(primary: i64, committed: u32) -> u32 {
    u32::try_from(primary.clamp(0, i64::from(committed))).unwrap_or(0)
}

#[cfg(test)]
mod wheel_leech_tests {
    use super::*;

    #[test]
    fn conviction_leech_joins_equipment_without_wrapping() {
        let mut offence =
            oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence {
                life_leech: 1_000,
                mana_leech: u16::MAX - 5,
                ..Default::default()
            };
        let wheel = oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects {
            life_leech_hundredths_percent: 250,
            mana_leech_hundredths_percent: 10,
            ..Default::default()
        };

        apply_wheel_leech(&mut offence, &wheel);

        assert_eq!(offence.life_leech, 1_250);
        assert_eq!(offence.mana_leech, u16::MAX);
    }
}

#[cfg(test)]
mod component_tests {
    #[test]
    fn global_parity_wiki_200_damage_with_zaoan_helmet_protection_amulet_and_armor_9()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::ReferenceRationalPercent;
        use oteryn_gameplay_combat_rules::resolution::player_armor_mitigated;

        let constants = super::AttackConstants::checked_in().ok_or("attack constants")?;
        let helmet = ReferenceRationalPercent::new(5, 1)?;
        let amulet = ReferenceRationalPercent::new(6, 1)?;
        let equipped_total = ReferenceRationalPercent::new(11, 1)?;
        let helmet_only = super::player_melee_after_defence(200, [helmet], Some);
        assert_eq!(helmet_only, Some(190));
        for (draw, expected) in (0..4).zip([174, 173, 172, 171]) {
            let armor = |protected| {
                assert_eq!(protected, 178);
                let protected = u32::try_from(protected).ok()?;
                Some(i64::from(player_armor_mitigated(
                    constants, protected, 9, draw,
                )))
            };
            assert_eq!(
                super::player_melee_after_defence(200, [helmet, amulet], armor),
                Some(expected)
            );
            // The current equipment snapshot supplies one summed physical protection.
            assert_eq!(
                super::player_melee_after_defence(200, Some(equipped_total), armor),
                Some(expected)
            );
        }
        Ok(())
    }

    #[test]
    fn t174_converted_melee_wheel_preserves_both_mitigated_components()
    -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_gameplay_progression::{
            wheel::{WHEEL_SLOTS, WheelAllocation, WheelSlots},
            wheel_effects::derive_runtime_effects,
            wheel_gem_data::WheelGemData,
        };
        let data = WheelGemData::embedded()?;
        let mut points = [0; WHEEL_SLOTS];
        let mut remaining = 250u16;
        for (index, slot) in data.wheel()["topology"]
            .as_array()
            .ok_or("topology")?
            .iter()
            .enumerate()
        {
            if slot["domain"] == "green" {
                let capacity = u16::try_from(slot["capacity"].as_u64().ok_or("capacity")?)?;
                points[index] = capacity.min(remaining);
                remaining -= points[index];
            }
        }
        assert_eq!(remaining, 0);
        let allocation = WheelAllocation {
            wheel_ruleset_revision: Some(data.revision().to_owned()),
            wheel_revision: 1,
            slots: WheelSlots::new(points).map_err(|_| "wheel slots")?,
            current: true,
        };
        let effects = derive_runtime_effects(data.wheel(), &allocation, "knight", 1000, true, true)
            .ok_or("effects")?;
        assert_eq!(effects.flat_damage_bonus(), Some(4));
        let parts = super::finish_melee_components([50, 50], Some, None, |primary, secondary| {
            effects.finish_damage_pair(primary, secondary, 1000, 1000, false)
        });
        assert_eq!(parts, Some([54, 54]));
        assert_eq!(parts.map(|parts| parts[0] + parts[1]), Some(108));
        Ok(())
    }

    #[test]
    fn t174_converted_melee_native_health_and_cruelty_precede_wheel() {
        let parts = super::finish_melee_components(
            [50, 50],
            |primary| {
                assert_eq!(primary, 50);
                Some(primary + 10)
            },
            Some(50),
            |primary, secondary| {
                assert_eq!((primary, secondary), (30, 25));
                Some((primary + 4, secondary + 4))
            },
        );
        assert_eq!(parts, Some([34, 29]));
        let mut wheel_called = false;
        assert_eq!(
            super::finish_melee_components([50, 50], Some, Some(100), |_, _| {
                wheel_called = true;
                None
            }),
            None
        );
        assert!(!wheel_called, "fully drained health must not reach Wheel");
    }

    #[test]
    fn t174_converted_melee_analyser_uses_final_scaled_components() {
        let boosted = super::boost_attack_components([50, 50], 20, 2500);
        assert_eq!(boosted, [75, 75]);
        assert_eq!(super::boost_attack_components([50, 50], 25, 0), [63, 63]);
        assert_eq!(super::reported_primary(boosted[0], 150), 75);
        // Lethal clipping uses all of the available primary before spending secondary.
        assert_eq!(super::reported_primary(boosted[0], 120), 75);
        assert_eq!(super::reported_primary(boosted[0], 0), 0);
    }

    #[test]
    fn crystal_equipment_zero_talisman_contribution_preserves_prey_rounding() {
        assert_eq!(
            super::boost_attack_components([1, 1], 25, 300),
            super::boost_attack_components([1, 1], 25, 0),
        );
    }

    #[test]
    fn t174_elite_bounty_converted_melee_reports_halved_components() -> Result<(), &'static str> {
        use crate::content::ProjectV2RangedElement as E;
        use crate::durability::task_board::BountyTalismanSnapshot;
        use oteryn_gameplay_quests::quest::task_board::full::{
            BountyStatus, BountyTask, TaskBoardData,
        };
        let mut board = TaskBoardData::default();
        board.bounty.state = BountyStatus::Active;
        board.bounty.active = Some(BountyTask {
            elite: true,
            dust: 0,
            race: "oteryn:creature.rat".into(),
            required: 25,
            current: 0,
            experience: 1850,
            points: 25,
            grade: 0,
            difficulty: 0,
            slot: 0,
        });
        let talisman = BountyTalismanSnapshot::from_board(&board, &Default::default(), true);
        let offence = oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence {
            elemental_conversion: Some((E::Fire, 50)),
            ..Default::default()
        };
        let (physical, elemental, element) = offence
            .convert_physical(100, 0, E::Physical)
            .ok_or("conversion")?;
        let boosted = super::boost_attack_components([physical, elemental], 20, 2500);
        let parts = super::elite_attack_components(boosted, talisman.elite("oteryn:creature.rat"));
        // 50 -> 60 after Prey -> 75 after Talisman -> 37 per component.
        // Halving the combined 150 would incorrectly land 75 instead of 74.
        assert_eq!(parts, [37, 37]);
        let landed = u32::try_from(parts[0] + parts[1]).map_err(|_| "landed")?;
        let reported_physical = super::reported_primary(parts[0], landed);
        let reported_elemental = landed - reported_physical;
        assert_eq!(
            (reported_physical, reported_elemental, landed),
            (37, 37, 74)
        );
        assert_eq!(
            crate::ranged::analyser_element(element),
            oteryn_protocol_oteryn::damage_element::DamageElement::Fire
        );
        assert_eq!(
            super::elite_attack_components(boosted, talisman.elite("oteryn:creature.cave_rat")),
            [75, 75]
        );
        Ok(())
    }

    #[test]
    fn crystal_equipment_pvp_swing_halves_loaded_battleaxe_components_individually()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::ProjectV2RangedElement;
        use crate::content::native_gameplay::{
            NativeGameplayInput, compile_native_gameplay, decode,
        };
        use oteryn_gameplay_combat_rules::resolution::swing_weapon;

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let room = crate::content::qualify_native_entry_room(
            crate::content::native_gameplay_test_world_id()?,
        )?;
        let state =
            decode(&compile_native_gameplay(room.compiled(), &input)?.server_artifact)?.state;
        let weapon = swing_weapon(&state, |slot| {
            (slot == 5).then_some(("oteryn:item.tibia.i49523", "definition-r1"))
        })
        .ok_or("Inferniarch Battleaxe")?;
        let (physical, elemental, element) = weapon.split_damage(107).ok_or("weapon components")?;
        assert_eq!(element, ProjectV2RangedElement::Fire);
        assert_eq!(
            super::pvp_swing_components((physical, elemental, element), false, 100),
            Some((physical / 2, elemental / 2, element)),
        );
        Ok(())
    }

    #[test]
    fn crystal_equipment_amber_slayer_uses_intrinsic_attack_for_swing()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::combat_attack::AttackConstants;
        use crate::content::native_gameplay::{
            NativeGameplayInput, compile_native_gameplay, decode,
        };
        use oteryn_gameplay_combat_rules::resolution::swing_weapon;

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let room = crate::content::qualify_native_entry_room(
            crate::content::native_gameplay_test_world_id()?,
        )?;
        let artifact = compile_native_gameplay(room.compiled(), &input)?;
        let state = decode(&artifact.server_artifact)?.state;
        let weapon = swing_weapon(&state, |slot| {
            (slot == 5).then_some(("oteryn:item.tibia.i47368", "definition-r1"))
        })
        .ok_or("Amber slayer")?;
        let constants = AttackConstants::checked_in().ok_or("attack constants")?;
        let (_, attack, _) =
            super::melee_swing_formula(constants, crate::spell::Vocation::Knight, weapon);
        assert_eq!(attack, 50);
        assert_eq!(
            weapon.split_damage(100),
            Some((0, 100, crate::content::ProjectV2RangedElement::Death))
        );
        Ok(())
    }

    #[test]
    fn crystal_equipment_pure_elemental_swing_formula_can_roll_zero()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::combat_attack::AttackConstants;
        use crate::content::native_gameplay::{
            NativeGameplayInput, compile_native_gameplay, decode,
        };
        use crate::spell::formula::FormulaInputs;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let room = crate::content::qualify_native_entry_room(
            crate::content::native_gameplay_test_world_id()?,
        )?;
        let state =
            decode(&compile_native_gameplay(room.compiled(), &input)?.server_artifact)?.state;
        let constants = AttackConstants::checked_in().ok_or("attack constants")?;
        for id in [47368, 47369, 47370, 47374, 47375, 47376] {
            let key = format!("oteryn:item.tibia.i{id}");
            let weapon = oteryn_gameplay_combat_rules::resolution::swing_weapon(&state, |slot| {
                (slot == 5).then_some((key.as_str(), "definition-r1"))
            })
            .ok_or("pure elemental weapon")?;
            let (formula, attack_value, _) =
                super::melee_swing_formula(constants, crate::spell::Vocation::Knight, weapon);
            let (minimum, maximum) = formula.bounds(&FormulaInputs {
                level: 330,
                magic_level: 0,
                base_power: None,
                attack_skill: 100,
                attack_value,
                attack_factor: 1.0,
                shielding_skill: 0,
                shield_defense: None,
            })?;
            assert_eq!(minimum, 0, "{id}");
            assert!(maximum > 0, "{id}");
        }
        Ok(())
    }

    #[test]
    fn autoatk_monk_and_knight_select_their_own_formula() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::SwingWeapon;
        use crate::combat_attack::AttackConstants;
        use crate::spell::Vocation;
        use crate::spell::formula::FormulaInputs;

        let constants = AttackConstants::checked_in().ok_or("checked-in constants parse")?;
        for (vocation, expected, unarmed, revision) in [
            (
                Vocation::Monk,
                (293, 872),
                (129, 218),
                "formula:player-monk",
            ),
            (
                Vocation::ExaltedMonk,
                (293, 872),
                (129, 218),
                "formula:player-monk",
            ),
            (
                Vocation::Knight,
                (196, 486),
                (114, 159),
                "formula:player-melee",
            ),
            (
                Vocation::EliteKnight,
                (196, 486),
                (114, 159),
                "formula:player-melee",
            ),
        ] {
            let (formula, attack_value, actual_revision) = super::melee_swing_formula(
                constants,
                vocation,
                SwingWeapon::Melee {
                    attack: 44,
                    elemental: None,
                    skill: oteryn_gameplay_combat_rules::resolution::MeleeSkill::Fist,
                },
            );
            let inputs = FormulaInputs {
                level: 500,
                magic_level: 0,
                base_power: None,
                attack_skill: 100,
                attack_value,
                attack_factor: 1.0,
                shielding_skill: 0,
                shield_defense: None,
            };
            assert_eq!(formula.bounds(&inputs), Ok(expected), "{vocation:?}");
            assert_eq!(actual_revision, revision);
            let (formula, attack_value, actual_revision) =
                super::melee_swing_formula(constants, vocation, SwingWeapon::Fists);
            assert_eq!(
                formula.bounds(&FormulaInputs {
                    attack_value,
                    ..inputs
                }),
                Ok(unarmed)
            );
            assert_eq!(
                actual_revision,
                if revision == "formula:player-monk" {
                    revision
                } else {
                    "formula:player-fist"
                }
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_combat_rules::resolution::MeleeSkill;

    #[test]
    fn cleave_scales_each_intrinsic_melee_component() {
        // Eldritch Claymore: 6 physical + 50 fire attack, 3% cleave.
        let fire = ProjectV2RangedElement::Fire;
        let weapon = SwingWeapon::Melee {
            attack: 6,
            elemental: Some((50, fire)),
            skill: MeleeSkill::Sword,
        };
        assert_eq!(split(weapon, 112, None), Some((12, 100, fire)));
        assert_eq!(split(weapon, 112, Some(300)), Some((0, 3, fire)));
    }
}
