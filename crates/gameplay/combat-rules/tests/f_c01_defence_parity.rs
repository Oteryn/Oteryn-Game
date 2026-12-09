use oteryn_gameplay_combat_rules::attack::formulas::DefenceSource;
use oteryn_gameplay_combat_rules::attack::{AttackConstants, FightMode, player_melee_formula};
use oteryn_gameplay_combat_rules::resolution::player_defence::{
    HandDefence, player_defence_bounds,
};
use oteryn_gameplay_combat_rules::resolution::swing_mitigated_with_block;
use oteryn_gameplay_content::content::spell_data::formula::FormulaInputs;
use oteryn_gameplay_progression::hit_training::HitBlock;
use oteryn_simulation_determinism::GameplayDecisionRoot;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn shielding_roll_bounds_follow_the_stance_only_during_the_swing_interval() -> TestResult {
    let constants = AttackConstants::checked_in().ok_or("attack constants")?;
    let shield = HandDefence {
        source: DefenceSource::Shield,
        value: 26,
        skill_index: Some(5),
    };
    // Crystal 201189f8 src/creatures/players/player.cpp:658-687,722-737.
    // Effective defence 26 (base 20 with the shield adjustment), skill 20.
    // Crystal src/creatures/creature.cpp:897-903 rolls from half to full defence.
    for (mode, during_swing) in [
        (FightMode::Offensive, (7, 15)),
        (FightMode::Balanced, (11, 22)),
        (FightMode::Defensive, (15, 30)),
    ] {
        assert_eq!(
            player_defence_bounds(constants, shield, 20, mode, true),
            Some(during_swing)
        );
        assert_eq!(
            player_defence_bounds(constants, shield, 20, mode, false),
            Some((15, 30))
        );
    }
    Ok(())
}

#[test]
fn shielding_short_circuits_armour_and_partial_blocks_leave_exact_damage() -> TestResult {
    let constants = AttackConstants::checked_in().ok_or("attack constants")?;
    let root = GameplayDecisionRoot::from_bytes([7; 32]);
    // Crystal 201189f8 src/creatures/creature.cpp:897-929.
    // A defence roll of 7 occurs before armour. Armour 2 reduces by exactly 1.
    for (raw, defence, armor, expected) in [
        (7, Some((7, 7)), 2, (0, HitBlock::Defence)),
        (8, Some((7, 7)), 2, (0, HitBlock::Armor)),
        (20, Some((7, 7)), 2, (12, HitBlock::Unblocked)),
        (20, None, 2, (19, HitBlock::Unblocked)),
        // Current Tibia Armor Reduction uses floor(armor / 2), including armour 1.
        // https://tibia.fandom.com/wiki/Armor_Reduction
        (20, None, 1, (20, HitBlock::Unblocked)),
    ] {
        assert_eq!(
            swing_mitigated_with_block(
                &root,
                constants,
                [1; 16],
                ([3; 16], 1),
                0,
                raw,
                defence,
                armor
            ),
            Some(expected),
            "raw damage {raw}, defence {defence:?}, armour {armor}",
        );
    }
    Ok(())
}

#[test]
fn live_melee_uses_the_same_attack_factor_across_fight_stances() -> TestResult {
    let constants = AttackConstants::checked_in().ok_or("attack constants")?;
    // Crystal 201189f8 src/creatures/players/player.cpp:714-719 fixes the attack
    // factor at 1.2. Oteryn applies it to its TibiaTools-calibrated melee bounds.
    let melee = player_melee_formula(constants);
    for mode in [
        FightMode::Offensive,
        FightMode::Balanced,
        FightMode::Defensive,
    ] {
        let inputs = FormulaInputs {
            level: 20,
            magic_level: 0,
            base_power: None,
            attack_skill: 20,
            attack_value: 20,
            attack_factor: constants.fight_mode(mode).attack_factor,
            shielding_skill: 0,
            shield_defense: None,
        };
        assert_eq!(melee.bounds(&inputs), Ok((16, 53)), "{mode:?}");
    }
    Ok(())
}
