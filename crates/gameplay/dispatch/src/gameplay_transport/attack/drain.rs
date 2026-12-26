//! Ordered phases of the Channel owner's auto-attack pass.

#[cfg(test)]
use super::charm_combat;
#[cfg(test)]
use super::charm_combat::AutoAttackTarget;
use super::*;
#[cfg(test)]
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::gameplay_transport::node_metrics::{RuntimeUser, wait_runtime};
#[cfg(test)]
use crate::spell::formula::FormulaInputs;
#[cfg(test)]
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
#[cfg(test)]
use sha2::Digest;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::drain::creature_melee_damage;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::drain::SelectedSwing;
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::drain::AttackOwners;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::drain::{
    apply_wheel_leech, boost_attack_components, elite_attack_components, finish_melee_components,
    reported_primary,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::drain::{
    player_melee_after_defence, pvp_swing_components,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::drain::{
    melee_swing_formula, swing_lands,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::drain::CLEAR_RANGED_TARGET_AFTER_PAYMENT;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::drain::PvpEquipment;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::drain::{
    SwingDamageContext, draw_swing_damage, select_swing,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn drain_auto_attacks(&self) {
        self.combat().drain_auto_attacks().await;
    }

    pub(in crate::gameplay_transport) async fn tick_auto_attacks(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.combat().tick_auto_attacks(actor, session).await;
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn drain_auto_attacks_at(
        &self,
        now: SemanticTimeMicros,
    ) {
        self.combat().drain_auto_attacks_at(now).await;
    }

    // Preserve the owner order without blocking position readers behind a lower owner.
    pub(in crate::gameplay_transport) async fn lock_attack_owners(&self) -> AttackOwners<'_> {
        let wait = wait_runtime(RuntimeUser::Attack);
        loop {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                drop(runtime);
                drop(self.states.spell_states.lock().await);
                continue;
            };
            let Ok(objects) = self.door.try_lock() else {
                drop(states);
                drop(runtime);
                drop(self.door.lock().await);
                continue;
            };
            let Ok(attack) = self.states.attack.try_lock() else {
                drop(objects);
                drop(states);
                drop(runtime);
                drop(self.states.attack.lock().await);
                continue;
            };
            return (wait.held(runtime), states, objects, attack);
        }
    }

    pub(in crate::gameplay_transport) async fn run_starved_swings(&self) {
        self.combat().run_starved_swings().await;
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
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
mod tests {
    use super::charm_combat::tests::assigned_auto_attack_outcomes;
    use super::{AutoAttackTarget, EquippedOffence, charm_combat};
    use super::{melee_swing_formula, swing_lands};

    #[test]
    fn cleave_extension_hit_triggers_no_charms() {
        let target = AutoAttackTarget::classify(true, false);
        let triggered: Vec<_> = ["low_blow", "savage_blow", "wound"]
            .into_iter()
            .filter(|name| {
                let (damage, hit) = assigned_auto_attack_outcomes(target, name);
                !damage.is_empty() || !hit.is_empty()
            })
            .collect();
        assert!(triggered.is_empty(), "Cleave triggered {triggered:?}");
    }

    #[test]
    fn cleave_primary_hit_keeps_charms_and_leech() {
        let primary = AutoAttackTarget::classify(false, false);
        for name in ["low_blow", "savage_blow"] {
            let (outcomes, _) = assigned_auto_attack_outcomes(primary, name);
            let mut offence = EquippedOffence::default();
            charm_combat::bonuses(&mut offence, &outcomes);
            assert!(
                offence.critical_chance > 0 || offence.critical_damage > 0,
                "{name}"
            );
        }
        let equipment = EquippedOffence::from_sums(0, 0, 1600, 800);
        for (name, life) in [("vampiric_embrace", true), ("voids_call", false)] {
            let (_, outcomes) = assigned_auto_attack_outcomes(primary, name);
            let mut offence = equipment.clone();
            charm_combat::committed_hit_bonuses(&mut offence, &outcomes, false);
            if life {
                assert!(offence.life_leech > equipment.life_leech);
                assert_eq!(offence.mana_leech, equipment.mana_leech);
            } else {
                assert_eq!(offence.life_leech, equipment.life_leech);
                assert!(offence.mana_leech > equipment.mana_leech);
            }
        }
    }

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
    fn t174_elite_bounty_converted_melee_scales_each_component() -> Result<(), &'static str> {
        use crate::content::ProjectV2RangedElement as E;
        use crate::durability::task_board::BountyTalismanSnapshot;
        use oteryn_gameplay_quests::quest::task_board::full::{
            BountyStatus, BountyTask, TaskBoardData,
        };
        let mut board = TaskBoardData::default();
        board.bounty.state = BountyStatus::Active;
        board.bounty.active = Some(BountyTask {
            content_generation: None,
            rarity_bonus_raised_grade: None,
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
        // 50 -> 60 after Prey -> 75 after Talisman -> 56 per component.
        assert_eq!(parts, [56, 56]);
        let landed = u32::try_from(parts[0] + parts[1]).map_err(|_| "landed")?;
        let reported_physical = super::reported_primary(parts[0], landed);
        let reported_elemental = landed - reported_physical;
        assert_eq!(
            (reported_physical, reported_elemental, landed),
            (56, 56, 112)
        );
        assert_eq!(
            super::ranged::analyser_element(element),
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
        let (_, attack, _) = melee_swing_formula(constants, crate::spell::Vocation::Knight, weapon);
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
                melee_swing_formula(constants, crate::spell::Vocation::Knight, weapon);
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
        use crate::combat_attack::AttackConstants;
        use crate::gameplay_transport::attack::SwingWeapon;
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
            let (formula, attack_value, actual_revision) = melee_swing_formula(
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
                melee_swing_formula(constants, vocation, SwingWeapon::Fists);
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

    #[test]
    fn a_zero_swing_meets_the_targets_defence() {
        assert!(
            swing_lands(0),
            "a 0 swing at a creature or a player is blocked"
        );
        assert!(swing_lands(5));
        assert!(!swing_lands(-1));
    }
}
