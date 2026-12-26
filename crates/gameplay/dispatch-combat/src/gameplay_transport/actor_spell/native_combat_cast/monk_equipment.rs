//! Lower the qualified equipment attacks through the existing native combat owner.

use crate::content::native_gameplay::NativeGameplayState;
use crate::gameplay_transport::actor_spell::native_combat_cast::{
    area_candidates, ordinary_combat, reject,
};
use crate::spell::cast::PlayerSpellState;
use crate::spell::chain::TilePosition;
use crate::spell::native_combat::{
    AreaPlan, CombatPlan, Direction, Element, MagnitudePlan, NativeCombatFacts, NativeCombatPlan,
};
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::spell::{Execution, SpellDefinition};
use oteryn_gameplay_spell_rules::native_actor_states::{
    ActorSkill, AttackArea, DamageElement, EquipmentAttackPlan, EquipmentFacts, HandItem, HandKind,
};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const SHIELD_BASH: &str = "candidate:spell/shield_bash";

pub const SHIELD_SLAM: &str = "candidate:spell/shield_slam";

pub fn applies(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution, Execution::NativeProfile(profile)
        if profile.spell()["execution"]["native_behavior"]["key"] == "equipment_attack"
            && matches!(spell.key.as_str(),
                "candidate:spell/flurry_of_blows" | "candidate:spell/sweeping_takedown" | SHIELD_BASH | SHIELD_SLAM))
}

pub fn facts(
    content: &NativeGameplayState,
    owned: &OwnedCastFacts,
    spell: &SpellDefinition,
    caster: &crate::spell::CasterState,
    now: SemanticTimeMicros,
) -> Result<EquipmentFacts, SpellCastDisposition> {
    use crate::content::ReferenceItemField as F;
    use crate::content::ReferenceWeaponType as W;
    if matches!(spell.key.as_str(), SHIELD_BASH | SHIELD_SLAM) {
        let mut shield: Option<HandItem> = None;
        for slot in [6, 5] {
            let Some(item) = owned
                .equipment()
                .items
                .iter()
                .find(|item| item.slot == slot)
            else {
                continue;
            };
            let item = content
                .item_policy(
                    &item.definition.production_key,
                    &item.definition.revision_ref,
                )
                .ok_or(SpellCastDisposition::Rejected)?;
            if let F::Known(weapon) = &item.record().semantics.weapon
                && weapon.weapon_type == F::Known(W::Shield)
                && let F::Known(defense) = weapon.defense
            {
                let defense =
                    u32::try_from(defense.0).map_err(|_| SpellCastDisposition::Rejected)?;
                if shield.is_none_or(|current| current.defense < defense) {
                    shield = Some(HandItem {
                        kind: HandKind::Shield,
                        attack: 0,
                        defense,
                        bond: None,
                    });
                }
            }
        }
        return Ok(EquipmentFacts {
            level: caster.level,
            left: shield,
            right: None,
            effective_skills: BTreeMap::from([(ActorSkill::Shielding, caster.shielding_skill)]),
            flurry_enlarged: false,
            shield_slam_grade: if spell.key == SHIELD_SLAM && owned.has_current_wheel(now.get()) {
                owned
                    .wheel_stage("augmented_shield_slam", now.get())
                    .map_err(|_| SpellCastDisposition::Rejected)?
            } else {
                0
            },
            harmony: None,
        });
    }
    let mut left = None;
    let mut effective_skills = BTreeMap::new();
    if let Some(item) = owned.equipment().items.iter().find(|item| item.slot == 5) {
        let item = content
            .item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            )
            .ok_or(SpellCastDisposition::Rejected)?;
        if let F::Known(weapon) = &item.record().semantics.weapon {
            let skill = match weapon.weapon_type {
                F::Known(W::Fist) => Some(ActorSkill::Fist),
                F::Known(W::Sword) => Some(ActorSkill::Sword),
                F::Known(W::Axe) => Some(ActorSkill::Axe),
                F::Known(W::Club) => Some(ActorSkill::Club),
                F::Known(W::Distance) => Some(ActorSkill::Distance),
                _ => None,
            };
            if let Some(skill) = skill {
                let bond = match ordinary_combat::monk_weapon_element(content, owned.equipment())? {
                    Element::Earth => Some(DamageElement::Earth),
                    Element::Energy => Some(DamageElement::Energy),
                    _ => None,
                };
                left = Some(HandItem {
                    kind: HandKind::Weapon(skill),
                    attack: caster.attack_value,
                    defense: 0,
                    bond,
                });
                effective_skills.insert(skill, caster.attack_skill);
            }
        }
    }
    let flurry_enlarged = spell.key == "candidate:spell/flurry_of_blows"
        && owned.has_current_wheel(now.get())
        && owned
            .wheel_stage(&spell.name, now.get())
            .map_err(|_| SpellCastDisposition::Rejected)?
            > 0;
    Ok(EquipmentFacts {
        level: caster.level,
        left,
        right: None,
        effective_skills,
        flurry_enlarged,
        shield_slam_grade: 0,
        harmony: Some(caster.harmony_multiplier),
    })
}

pub fn apply_parity(
    spell: &SpellDefinition,
    caster: &crate::spell::CasterState,
    facts: &EquipmentFacts,
    plan: &mut EquipmentAttackPlan,
) -> Result<(), SpellCastDisposition> {
    let area = |rows: &[&str]| AttackArea::Matrix {
        rows: rows.iter().map(|row| (*row).to_owned()).collect(),
        directional: true,
    };
    let Execution::NativeProfile(profile) = &spell.execution else {
        return reject();
    };
    let power = profile.spell()["execution"]["native_behavior"]["parameters"]["base_power"]
        .as_u64()
        .ok_or(SpellCastDisposition::Rejected)? as f64;
    let base = crate::spell::formula::level_base_damage_healing(caster.level) as f64;
    let bounds = |minimum: f64, maximum: f64| {
        oteryn_gameplay_spell_rules::native_actor_states::MagnitudeBounds {
            minimum: minimum as i64,
            maximum: maximum as i64,
        }
    };
    if matches!(spell.key.as_str(), SHIELD_BASH | SHIELD_SLAM) {
        let defense = f64::from(
            facts
                .left
                .ok_or(SpellCastDisposition::NotAvailable)?
                .defense,
        );
        let skill = f64::from(caster.shielding_skill);
        // Crystal shield_bash.lua and shield_slam.lua.
        let (min_def, max_def, min_skill, max_skill) = if spell.key == SHIELD_BASH {
            (1.5, 2.5, 0.6, 1.0)
        } else {
            (1.4, 2.3, 0.55, 0.95)
        };
        let [shield] = plan.components.as_mut_slice() else {
            return reject();
        };
        shield.bounds = bounds(
            base + power + defense * min_def + skill * min_skill,
            base + power + defense * max_def + skill * max_skill,
        );
        return Ok(());
    }
    // Crystal calculateMonkSpellDamage and calculateAttackValue.
    let sweeping = spell.key == "candidate:spell/sweeping_takedown";
    let (skill, attack) = facts
        .left
        .map_or((0, 7), |hand| (caster.attack_skill, hand.attack));
    let weapon = (1.2 * f64::from(attack)).floor() * ((f64::from(skill) + 4.0) / 28.0);
    let attack_value = base + weapon;
    let factor = if sweeping { 1.0 } else { 0.6 };
    let total = power * attack_value / 100.0 + factor * attack_value;
    let rolled = bounds(total * 0.9, total * 1.1);
    plan.blocked_by_armor = false;
    if sweeping {
        let [inner, outer] = plan.components.as_mut_slice() else {
            return reject();
        };
        inner.area = area(&["xxx", "xCx", "x.x"]);
        outer.area = area(&[".xxx.", "xxxxx", "x...x", "x.c.x", "x...x"]);
        inner.bounds = rolled;
        outer.bounds = rolled;
    } else {
        let [flurry] = plan.components.as_mut_slice() else {
            return reject();
        };
        flurry.bounds = rolled;
        if facts.flurry_enlarged {
            flurry.area = area(&["..x..", ".xxx.", "xxxxx", "xxCxx", "xx.xx"]);
        }
    }
    Ok(())
}

pub fn geometry(
    plan: &EquipmentAttackPlan,
    origin: TilePosition,
    facing: Direction,
) -> Result<Vec<BTreeSet<TilePosition>>, SpellCastDisposition> {
    plan.components
        .iter()
        .map(|component| {
            if component.area == AttackArea::Target {
                return Ok(BTreeSet::from([origin]));
            }
            let AttackArea::Matrix { rows, directional } = &component.area else {
                return reject();
            };
            let matrix = rows
                .iter()
                .map(|row| {
                    row.bytes()
                        .map(|cell| match cell {
                            b'x' => 1,
                            b'c' => 2,
                            b'C' => 3,
                            _ => 0,
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            area_candidates(
                &json!({"area": {"orthogonal": matrix, "directional": directional}}),
                origin,
                facing,
            )
        })
        .collect()
}

pub fn combat(
    equipment: &EquipmentAttackPlan,
    geometry: &[BTreeSet<TilePosition>],
    world: &NativeCombatFacts,
    damage_percent: i64,
    draw: &mut dyn FnMut(i64, i64) -> i64,
) -> Result<NativeCombatPlan, SpellCastDisposition> {
    let element = match equipment.element {
        DamageElement::Physical => Element::Physical,
        DamageElement::Earth => Element::Earth,
        DamageElement::Energy => Element::Energy,
        _ => return reject(),
    };
    let mut hits = Vec::new();
    let mut central_tiles = BTreeSet::new();
    let mut central_geometry_tiles = BTreeSet::new();
    for (component, geometry) in equipment.components.iter().zip(geometry) {
        let minimum = component.bounds.minimum;
        let maximum = component.bounds.maximum;
        let magnitude = draw(minimum, maximum);
        if !(minimum..=maximum).contains(&magnitude) {
            return reject();
        }
        let magnitude = magnitude
            .checked_mul(damage_percent)
            .ok_or(SpellCastDisposition::Rejected)?
            / 100;
        let tiles = geometry
            .iter()
            .copied()
            .filter(|position| {
                !world.floor_change_tiles.contains(position)
                    && world
                        .clear_sight
                        .contains(&(world.area_sight_origin, *position))
            })
            .collect::<BTreeSet<_>>();
        hits.extend(
            world
                .targets
                .iter()
                .filter(|target| {
                    target.id != world.caster
                        && target.legal
                        && tiles.contains(&target.position)
                        && (component.area != AttackArea::Target
                            || world.explicit_target == Some(target.id))
                })
                .map(|target| MagnitudePlan {
                    target: target.id,
                    magnitude,
                    bonus_percent: 0,
                    side_percent: None,
                    delay_ms: 0,
                }),
        );
        central_tiles.extend(tiles);
        central_geometry_tiles.extend(geometry);
    }
    Ok(NativeCombatPlan::Combat(CombatPlan {
        element,
        area: world.explicit_target.is_none().then_some(AreaPlan {
            origin: world.area_origin,
            central_tiles,
            central_geometry_tiles,
            side_tiles: BTreeSet::new(),
        }),
        hits,
        cooldown_ms: None,
        shared_cooldown: None,
        reduce_all_spell_cooldowns_ms: 0,
        block_armor: equipment.blocked_by_armor,
        use_weapon_charges: false,
        weapon_missile: false,
        dispel_paralysis_targets: Vec::new(),
        resolve_critical_and_fatal_once: true,
    }))
}

/// Crystal scales the rolled spender hit by the harmony points spent.
pub fn damage_percent(
    spell: &SpellDefinition,
    player: &PlayerSpellState,
    owned: &OwnedCastFacts,
    now: SemanticTimeMicros,
) -> Result<i64, SpellCastDisposition> {
    use oteryn_gameplay_spell_rules::native_actor_states::StandardStance;
    if spell.key != "candidate:spell/sweeping_takedown" {
        return Ok(100);
    }
    let monk = player.monk.as_ref().ok_or(SpellCastDisposition::Rejected)?;
    let Some(exponent) = monk.harmony().checked_sub(1) else {
        return Ok(100);
    };
    let virtue = if player.standard_stance() == Some(StandardStance::Harmony) {
        if monk.serene() { 6 } else { 3 }
    } else {
        0
    };
    let ascetic = if owned.has_current_wheel(now.get()) {
        owned
            .wheel_stage("ascetic", now.get())
            .map_err(|_| SpellCastDisposition::Rejected)?
    } else {
        0
    };
    Ok(100 + ((7 + virtue + i64::from(ascetic)) << exponent))
}
