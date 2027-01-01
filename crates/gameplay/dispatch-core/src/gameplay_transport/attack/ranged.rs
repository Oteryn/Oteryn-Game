//! Core part of `gameplay_transport::attack::ranged`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::drain::SelectedSwing;
use super::*;
use crate::content::ProjectV2RangedElement as Element;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::spell::formula::Formula;
use crate::spell::formula::FormulaInputs;
use oteryn_gameplay_combat_rules::attack::ranged::player_distance_formula;
use oteryn_gameplay_combat_rules::attack::ranged::shot_hit_chance;
use oteryn_gameplay_combat_rules::attack::ranged::shot_hits;
use oteryn_gameplay_combat_rules::attack::ranged::wand_formula;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RangedContent {
    #[serde(rename = "source")]
    _source: &'static str,
    pub wand_ranges: [(&'static str, u8); 2],
    pub throwing: [(&'static str, Consumption); 16],
    pub arrows: [(&'static str, ScriptedArrow); 8],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static RANGED: std::sync::LazyLock<RangedContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/combat/ranged-weapons.json"
    ))
    .expect("invalid ranged content")
});

#[test]
fn ranged_content_invariants() {
    assert_eq!(RANGED.wand_ranges.len(), 2);
    assert!(RANGED.wand_ranges.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(RANGED.throwing.len(), 16);
    assert!(
        RANGED
            .throwing
            .iter()
            .enumerate()
            .all(|(i, row)| !RANGED.throwing[..i].iter().any(|prior| prior.0 == row.0))
    );
    assert_eq!(RANGED.arrows.len(), 8);
    assert!(
        RANGED
            .arrows
            .iter()
            .enumerate()
            .all(|(i, row)| !RANGED.arrows[..i].iter().any(|prior| prior.0 == row.0))
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum ScriptedArrow {
    Poison,
    Burst,
    Diamond,
    Shatterstorm,
    Firestorm,
    Terrastorm,
    Froststorm,
    Thunderstorm,
}

impl ScriptedArrow {
    pub fn radius(self) -> u32 {
        match self {
            Self::Poison => 0,
            Self::Burst => 1,
            Self::Diamond
            | Self::Shatterstorm
            | Self::Firestorm
            | Self::Terrastorm
            | Self::Froststorm
            | Self::Thunderstorm => 2,
        }
    }

    pub fn is_area(self) -> bool {
        self.radius() > 0
    }

    // Crystal *storm_arrow.lua: the script's combat type is the element of the whole hit,
    // whatever the ammunition item authors.
    pub fn element(self) -> Option<Element> {
        match self {
            Self::Poison | Self::Burst | Self::Diamond => None,
            Self::Shatterstorm => Some(Element::Physical),
            Self::Firestorm => Some(Element::Fire),
            Self::Terrastorm => Some(Element::Earth),
            Self::Froststorm => Some(Element::Ice),
            Self::Thunderstorm => Some(Element::Energy),
        }
    }

    pub fn affects(self, center: MovementLocalPosition, at: MovementLocalPosition) -> bool {
        let (dx, dy) = (center.x.abs_diff(at.x), center.y.abs_diff(at.y));
        at.floor == center.floor
            && dx.max(dy) <= self.radius()
            // Crystal diamond_arrow.lua:1–7 excludes the four outer corners.
            && (self != Self::Diamond || dx + dy < 4)
            // Crystal *storm_arrow.lua:2-8 masks the 13 squares within two steps.
            && (self.element().is_none() || dx + dy <= 2)
    }

    // Crystal combat.cpp:229–237 and weapons.cpp:984–1018 implement the
    // skill formula for Poison, Burst and the storm arrows. Diamond supplies its own skill callback.
    pub fn bounds(self, inputs: &FormulaInputs) -> (u32, u32) {
        match self {
            Self::Diamond => {
                let level = f64::from(inputs.level) * 0.2;
                let distance = 0.09
                    * inputs.attack_factor
                    * f64::from(inputs.attack_skill)
                    * f64::from(inputs.attack_value);
                (level as u32, (distance + level) as u32)
            }
            Self::Poison
            | Self::Burst
            | Self::Shatterstorm
            | Self::Firestorm
            | Self::Terrastorm
            | Self::Froststorm
            | Self::Thunderstorm => {
                let distance = (0.09_f32 * inputs.attack_factor as f32)
                    * inputs.attack_skill as f32
                    * inputs.attack_value as f32;
                (0, (distance + (inputs.level / 5) as f32).round() as u32)
            }
        }
    }

    pub fn damage(
        self,
        inputs: &FormulaInputs,
        root: &GameplayDecisionRoot,
        occurrence: oteryn_simulation_determinism::DecisionOccurrenceId,
    ) -> Option<(i64, &'static str)> {
        let (minimum, maximum) = self.bounds(inputs);
        let draw = oteryn_simulation_determinism::deterministic_decision_u64(
            root,
            occurrence,
            "attack.scripted-arrow-damage",
            0,
        )
        .ok()?;
        let damage = oteryn_gameplay_domain::domain::source_normal_draw::source_normal_draw(
            draw, minimum, maximum,
        )?;
        let revision = match self {
            Self::Poison => "formula:poison-arrow",
            Self::Burst => "formula:burst-arrow",
            Self::Diamond => "formula:diamond-arrow",
            Self::Shatterstorm => "formula:shatterstorm-arrow",
            Self::Firestorm => "formula:firestorm-arrow",
            Self::Terrastorm => "formula:terrastorm-arrow",
            Self::Froststorm => "formula:froststorm-arrow",
            Self::Thunderstorm => "formula:thunderstorm-arrow",
        };
        Some((i64::from(damage), revision))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangedLoadout {
    pub equipment: EquipmentSnapshot,
    pub weapon: EquippedItem,
    pub projectile: Option<EquippedItem>,
    pub range: u8,
    /// Tiles the selected proficiency perks add to `range`.
    pub range_bonus: u8,
    pub consumption: Consumption,
    pub projectile_min_level: u16,
    pub ammunition_selection_level: Option<u32>,
    pub damage: RangedDamage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum Consumption {
    Always,
    Break(u8),
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangedDamage {
    Distance {
        /// Projectile or throwing-weapon attack, including proficiency.
        attack: u32,
        /// Launcher attack contributes only to the roll and displayed attack.
        launcher_attack: u32,
        elemental_attack: u32,
        element: Element,
        chance: i8,
        cap: u8,
        launcher_bonus: i8,
    },
    Magic {
        min: u16,
        max: u16,
        element: Element,
        mana: u16,
    },
}

impl RangedLoadout {
    fn uses_launcher_ammunition(&self) -> bool {
        self.projectile
            .as_ref()
            .is_some_and(|projectile| projectile.item_instance_id != self.weapon.item_instance_id)
    }

    pub fn scripted_arrow(&self) -> Option<ScriptedArrow> {
        let key = &self.projectile.as_ref()?.definition.production_key;
        RANGED
            .arrows
            .iter()
            .find(|row| row.0 == key)
            .map(|row| row.1)
    }

    pub fn hits_target(
        &self,
        entry: &ActorAttack,
        selected: &SelectedSwing,
        from: MovementLocalPosition,
        to: MovementLocalPosition,
        root: &GameplayDecisionRoot,
        offence: &EquippedOffence,
    ) -> Option<bool> {
        let (dx, dy) = (from.x.abs_diff(to.x), from.y.abs_diff(to.y));
        let draw = swing_draw(
            root,
            entry.actor,
            selected.swing.lineage,
            selected.ordinal,
            b"hit-chance",
            "attack.hit-chance",
            0,
            99,
        )?;
        let perfect = matches!(self.damage, RangedDamage::Distance { .. })
            && (offence.perfect_damage(dx, dx) != 0 || offence.perfect_damage(dy, dy) != 0);
        Some(
            perfect
                || self.hit(
                    dx.max(dy),
                    selected.skills.attack,
                    selected.character_facts.level,
                    u64::try_from(draw).ok()?,
                )?,
        )
    }

    pub fn mana(&self) -> u32 {
        match self.damage {
            RangedDamage::Magic { mana, .. } => u32::from(mana),
            _ => 0,
        }
    }
    /// PROF_EFFECT0 §4.3: the perk adds to the shoot range, up to the seven tiles of RANGED-0.
    pub fn shoot_range(&self) -> u8 {
        self.range
            .max(self.range.saturating_add(self.range_bonus).min(7))
    }
    /// Sets the perk tiles on a held weapon; the shared loadout is copied only on a change.
    pub fn set_range_bonus(loadout: &mut Arc<Self>, tiles: u8) {
        if loadout.range_bonus != tiles {
            Arc::make_mut(loadout).range_bonus = tiles;
        }
    }
    pub fn ready(&self, distance: u32, sight: bool, mana: u32) -> Result<(), ShotRefusal> {
        shot_gate(
            self.shoot_range(),
            distance,
            sight,
            !matches!(self.damage, RangedDamage::Distance { .. }) || self.projectile.is_some(),
            mana,
            self.mana(),
        )
    }
    pub fn formula(&self) -> Option<(Formula, u32, &'static str)> {
        match self.damage {
            RangedDamage::Distance {
                attack,
                launcher_attack,
                elemental_attack,
                ..
            } => {
                // Launcher ammo contributes its elemental attack to the roll.
                // A throwing weapon uses those points only to split that roll.
                let ammunition = self.uses_launcher_ammunition();
                Some((
                    player_distance_formula(),
                    attack
                        .checked_add(launcher_attack)?
                        .checked_add(if ammunition { elemental_attack } else { 0 })?,
                    "formula:player-distance",
                ))
            }
            RangedDamage::Magic { min, max, .. } => Some((
                wand_formula(u32::from(min), u32::from(max))?,
                0,
                "formula:player-wand",
            )),
        }
    }
    pub fn roll_bounds(
        &self,
        formula: &Formula,
        inputs: &crate::spell::formula::FormulaInputs,
        creature: bool,
    ) -> Option<(i64, i64)> {
        let (minimum, maximum) = formula.bounds(inputs).ok()?;
        // Crystal weapons.cpp:1015–1025 scales elemental launcher ammo
        // before drawing. The player path still halves damage after the roll.
        if matches!(
            self.damage,
            RangedDamage::Distance {
                elemental_attack: 1..,
                ..
            }
        ) && self.uses_launcher_ammunition()
        {
            return Some(if creature {
                (minimum / 2, maximum / 2)
            } else {
                (minimum / 4, maximum)
            });
        }
        Some((minimum, maximum))
    }

    pub fn hit(&self, distance: u32, skill: u32, level: u32, draw: u64) -> Option<bool> {
        // Crystal 201189f8 weapons.cpp:910-912 adds this bonus before the roll.
        let level_bonus = if level < 20 { 50 } else { 0 };
        match self.damage {
            RangedDamage::Distance {
                cap,
                chance,
                launcher_bonus,
                ..
            } => Some(shot_hits(
                shot_hit_chance(
                    u32::from(cap),
                    u32::try_from(chance).ok(),
                    Some(i32::from(launcher_bonus) + level_bonus),
                    distance.max(1),
                    skill,
                )?,
                draw,
            )),
            RangedDamage::Magic { .. } => Some(true),
        }
    }
    /// The `(physical, elemental, element)` parts of a roll. A storm arrow puts the whole
    /// roll in its own element.
    pub fn split(&self, damage: i64) -> Option<(i64, i64, Element)> {
        match self.scripted_arrow().and_then(ScriptedArrow::element) {
            Some(Element::Physical) => Some((damage, 0, Element::Physical)),
            Some(element) => Some((0, damage, element)),
            None => self.damage.split(damage),
        }
    }

    /// The elemental storm arrow this shot fires, if any.
    pub fn storm_element(&self) -> Option<Element> {
        self.scripted_arrow()
            .and_then(ScriptedArrow::element)
            .filter(|element| *element != Element::Physical)
    }

    /// Whether the elemental slot holds the shot's only primary damage (wands, rods and
    /// elemental storm arrows).
    pub fn elemental_primary(&self) -> bool {
        matches!(self.damage, RangedDamage::Magic { .. }) || self.storm_element().is_some()
    }

    /// The element of the shot's primary damage, which colours its damage text.
    pub fn primary_element(&self) -> oteryn_protocol_oteryn::damage_element::DamageElement {
        analyser_element(match self.damage {
            RangedDamage::Magic { element, .. } => element,
            RangedDamage::Distance { .. } => self.storm_element().unwrap_or(Element::Physical),
        })
    }
}

impl RangedDamage {
    pub fn split(self, damage: i64) -> Option<(i64, i64, Element)> {
        match self {
            RangedDamage::Magic { element, .. } => Some((0, damage, element)),
            RangedDamage::Distance {
                attack,
                elemental_attack,
                element,
                ..
            } => {
                if elemental_attack == 0 {
                    return Some((damage, 0, element));
                }
                let total = i64::from(attack.checked_add(elemental_attack)?);
                Some((
                    damage.checked_mul(i64::from(attack))? / total,
                    damage.checked_mul(i64::from(elemental_attack))? / total,
                    element,
                ))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotRefusal {
    OutOfRange,
    NotVisible,
    NoAmmunition,
    NotEnoughMana,
}

pub fn shot_gate(
    range: u8,
    distance: u32,
    sight: bool,
    ammunition: bool,
    mana: u32,
    cost: u32,
) -> Result<(), ShotRefusal> {
    if distance > u32::from(range) {
        Err(ShotRefusal::OutOfRange)
    } else if !sight {
        Err(ShotRefusal::NotVisible)
    } else if !ammunition {
        Err(ShotRefusal::NoAmmunition)
    } else if mana < cost {
        Err(ShotRefusal::NotEnoughMana)
    } else {
        Ok(())
    }
}

pub fn analyser_element(element: Element) -> oteryn_protocol_oteryn::damage_element::DamageElement {
    use oteryn_protocol_oteryn::damage_element::DamageElement as D;
    match element {
        Element::Physical => D::Physical,
        Element::Death => D::Death,
        Element::Earth => D::Earth,
        Element::Energy => D::Energy,
        Element::Fire => D::Fire,
        Element::Ice => D::Ice,
    }
}

#[test]
fn a_range_perk_lengthens_the_shot_up_to_seven_tiles() {
    let weapon = EquippedItem {
        tier: 0,
        slot: 5,
        item_instance_id: [1; 16],
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i8092".into(),
            revision_ref: "definition-r1".into(),
        },
        quantity: 1,
        state_revision: 1,
        wear: None,
    };
    let mut wand = Arc::new(RangedLoadout {
        equipment: EquipmentSnapshot {
            character: [2; 16],
            content_digest: [3; 32],
            character_revision: 1,
            revision: 1,
            combat_mode: None,
            items: vec![weapon.clone()],
        },
        weapon,
        projectile: None,
        range: 4,
        range_bonus: 0,
        consumption: Consumption::Never,
        projectile_min_level: 0,
        ammunition_selection_level: None,
        damage: RangedDamage::Magic {
            min: 1,
            max: 2,
            element: Element::Energy,
            mana: 0,
        },
    });
    let held = Arc::clone(&wand);
    assert_eq!(wand.ready(5, true, 0), Err(ShotRefusal::OutOfRange));
    RangedLoadout::set_range_bonus(&mut wand, 1);
    assert_eq!(wand.ready(5, true, 0), Ok(()));
    assert_eq!(wand.shoot_range(), 5, "the tile the Cyclopedia shows");
    assert_eq!(wand.ready(6, true, 0), Err(ShotRefusal::OutOfRange));
    assert_eq!(held.ready(5, true, 0), Err(ShotRefusal::OutOfRange));
    RangedLoadout::set_range_bonus(&mut wand, 9);
    assert_eq!(wand.ready(7, true, 0), Ok(()));
    assert_eq!(wand.ready(8, true, 0), Err(ShotRefusal::OutOfRange));
}
