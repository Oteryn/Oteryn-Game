//! RANGED-ATTACK-1: ranged facts and costs of the existing auto-attack owner.
use super::drain::SelectedSwing;
use super::*;
use crate::content::{ProjectV2RangedElement as Element, ProjectV2RangedWeapon};
use crate::content::{ReferenceItemField, ReferenceWeaponType};
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::spell::formula::{Formula, FormulaInputs};
use oteryn_gameplay_combat_rules::attack::ranged::{
    player_distance_formula, shot_hit_chance, shot_hits, wand_formula,
};
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_progression::hit_training::HitBlock;

mod from_memory;
pub(super) use from_memory::install_queued_shot;
use from_memory::{DecidedShot, ShotReads};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScriptedArrow {
    Poison,
    Burst,
    Diamond,
    Shatterstorm,
    Firestorm,
    Terrastorm,
    Froststorm,
    Thunderstorm,
}

#[derive(Debug, Clone)]
pub(super) enum ShotImpact {
    Ordinary,
    Refused,
    Area(Vec<ExactActorRef>),
}

// Crystal weapons.cpp selects among the center and its eight neighbours.
const MISS_OFFSETS: [(i32, i32); 9] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (0, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

fn missile_can_land(tile: Option<(native_combat_cast::TileFlags, bool)>) -> bool {
    tile.is_some_and(|(flags, immovable)| flags.present && !immovable)
}

impl ScriptedArrow {
    fn radius(self) -> u32 {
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

    fn is_area(self) -> bool {
        self.radius() > 0
    }

    // Crystal *storm_arrow.lua: the script's combat type is the element of the whole hit,
    // whatever the ammunition item authors.
    fn element(self) -> Option<Element> {
        match self {
            Self::Poison | Self::Burst | Self::Diamond => None,
            Self::Shatterstorm => Some(Element::Physical),
            Self::Firestorm => Some(Element::Fire),
            Self::Terrastorm => Some(Element::Earth),
            Self::Froststorm => Some(Element::Ice),
            Self::Thunderstorm => Some(Element::Energy),
        }
    }

    fn affects(self, center: MovementLocalPosition, at: MovementLocalPosition) -> bool {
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
    fn bounds(self, inputs: &FormulaInputs) -> (u32, u32) {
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

    pub(super) fn damage(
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

fn area_candidates(
    entry: &ActorAttack,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    center: MovementLocalPosition,
    radius: u32,
    now: SemanticTimeMicros,
) -> Vec<(ExactActorRef, MovementLocalPosition)> {
    let visible = runtime.visible_entities_near(center, u16::try_from(radius).unwrap_or(u16::MAX));
    visible
        .creatures
        .iter()
        .chain(visible.players.iter())
        .filter_map(|row| {
            let actor = row.actor;
            let at = runtime.read_actor_position(actor).ok()?.position();
            if actor == entry.actor
                || at.floor != center.floor
                || center.x.abs_diff(at.x).max(center.y.abs_diff(at.y)) > radius
            {
                return None;
            }
            let facts = target_facts(runtime, room, entry.actor, entry.session, actor, now).ok()?;
            (facts.present_and_visible
                && facts.attackable_kind
                && facts.alive
                && !facts.attacker_in_protection_zone
                && !facts.target_in_protection_zone
                && !facts.attacker_reentry_protected
                && !facts.target_reentry_protected)
                .then_some((actor, at))
        })
        .collect()
}

// The miss tile may move by one cell. Prepare native health metadata for
// every possible blast target before the combat owner takes the real swing.
pub(super) fn possible_area_targets(
    entry: &ActorAttack,
    selected: &SelectedSwing,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    now: SemanticTimeMicros,
) -> Vec<ExactActorRef> {
    let Some(arrow) = selected
        .weapon
        .ranged
        .as_ref()
        .and_then(|ranged| ranged.scripted_arrow())
        .filter(|arrow| arrow.is_area())
    else {
        return Vec::new();
    };
    let Ok(center) = runtime.read_actor_position(selected.target) else {
        return Vec::new();
    };
    area_candidates(
        entry,
        runtime,
        room,
        center.position(),
        arrow.radius() + 1,
        now,
    )
    .into_iter()
    .map(|(actor, _)| actor)
    .collect()
}

pub(super) fn poison_definition() -> Option<crate::foundation::ConditionDefinition> {
    use crate::foundation::{ConditionDefinition, DotElement};
    use oteryn_gameplay_foundation::foundation::condition::{DamageSchedule, DamageSegment};

    // Crystal poison_arrow.lua:7–12. The first tick is delayed by the full interval.
    ConditionDefinition::new_damage_schedule(
        crate::gameplay_transport::pvp_live::POISON_ARROW_CONDITION,
        1,
        DotElement::Poison,
        DamageSchedule::Fixed {
            delayed: true,
            segments: [(4, 3), (9, 2), (20, 1)]
                .map(|(count, amount)| DamageSegment {
                    count,
                    amount,
                    interval_ms: 4_000,
                })
                .into(),
        },
    )
}

pub(super) fn apply_creature_poison(
    runtime: &mut ChannelRuntimeV1,
    target: ExactActorRef,
    source: ExactActorRef,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
    now: SemanticTimeMicros,
) {
    let (Ok(before), Some(definition)) = (runtime.companion_snapshot(target), poison_definition())
    else {
        return;
    };
    let facts = crate::foundation::ApplicationFacts {
        now: now.get(),
        base_speed: 0,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: false,
        decision_root: root,
        occurrence,
    };
    let mut next = before.state.clone();
    if next
        .conditions
        .apply(
            &definition,
            Some(source),
            crate::foundation::ConditionSourceKind::Player,
            &next.policy.condition_immunities,
            &facts,
        )
        .is_ok()
    {
        let _ = runtime.compare_companion_state(&before, next);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RangedLoadout {
    pub(super) equipment: EquipmentSnapshot,
    pub(super) weapon: EquippedItem,
    pub(super) projectile: Option<EquippedItem>,
    pub(super) range: u8,
    consumption: Consumption,
    pub(super) projectile_min_level: u16,
    pub(super) ammunition_selection_level: Option<u32>,
    pub(super) damage: RangedDamage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Consumption {
    Always,
    Break(u8),
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RangedDamage {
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

pub(super) fn loadout(
    content: &NativeGameplayState,
    equipment: &EquipmentSnapshot,
    quiver_entries: &[EquippedItem],
    level: u32,
) -> Option<Option<Arc<RangedLoadout>>> {
    for slot in [6, 5] {
        let Some(weapon) = equipment.items.iter().find(|item| item.slot == slot) else {
            continue;
        };
        let policy = content.item_policy(
            &weapon.definition.production_key,
            &weapon.definition.revision_ref,
        )?;
        if let Some(profile) = &policy.record().authoring.ranged {
            let (range, damage, projectile, projectile_min_level) = match profile {
                ProjectV2RangedWeapon::Distance {
                    attack,
                    range_cells,
                    hit_chance,
                    ammunition,
                    ..
                } => {
                    // Extra quiver precedes Shield, then legacy direct-slot ammunition.
                    let candidates: Vec<_> = quiver_entries
                        .iter()
                        .map(|item| (item, true))
                        .chain(
                            equipment
                                .items
                                .iter()
                                .filter(|i| i.slot == 10)
                                .map(|item| (item, false)),
                        )
                        .filter_map(|(item, in_quiver)| {
                            use ReferenceItemField::{Conflict, Known, NotApplicable, Unknown};
                            let policy = content.item_policy(
                                &item.definition.production_key,
                                &item.definition.revision_ref,
                            )?;
                            let record = policy.record();
                            let profile = record.authoring.ranged.as_ref()?;
                            let ProjectV2RangedWeapon::Ammunition {
                                ammunition: kind, ..
                            } = profile
                            else {
                                return None;
                            };
                            let minimum = if in_quiver {
                                match &record.semantics.use_requirements {
                                    Known(requirements) => match requirements.min_level {
                                        Known(minimum) => minimum,
                                        Unknown | NotApplicable => 0,
                                        Conflict => return None,
                                    },
                                    Unknown | NotApplicable => 0,
                                    Conflict => return None,
                                }
                            } else {
                                0
                            };
                            (level >= u32::from(minimum)).then_some(
                                oteryn_gameplay_items::quick_loot::Ammunition {
                                    key: (item, profile, minimum),
                                    kind,
                                    quantity: item.quantity,
                                },
                            )
                        })
                        .collect();
                    let ammo = oteryn_gameplay_items::quick_loot::select_quiver_ammunition(
                        &ammunition,
                        &candidates,
                    )
                    .map(|ammo| ammo.key);
                    let (ammo_attack, chance, cap, element, elemental_attack) = match ammo {
                        Some((
                            _,
                            ProjectV2RangedWeapon::Ammunition {
                                attack,
                                hit_chance,
                                max_hit_chance,
                                element,
                                elemental_attack,
                                ..
                            },
                            _,
                        )) => (
                            *attack,
                            *hit_chance,
                            *max_hit_chance,
                            *element,
                            *elemental_attack,
                        ),
                        _ => (0, 0, 0, Element::Physical, 0),
                    };
                    (
                        *range_cells,
                        RangedDamage::Distance {
                            attack: u32::from(ammo_attack),
                            launcher_attack: u32::from(*attack),
                            elemental_attack: u32::from(elemental_attack),
                            element,
                            chance,
                            cap,
                            launcher_bonus: *hit_chance,
                        },
                        ammo.map(|(item, _, _)| item.clone()),
                        ammo.map_or(0, |(_, _, minimum)| minimum),
                    )
                }
                ProjectV2RangedWeapon::Throwing {
                    attack,
                    range_cells,
                    hit_chance,
                    max_hit_chance,
                    element,
                    elemental_attack,
                } => (
                    *range_cells,
                    RangedDamage::Distance {
                        attack: u32::from(*attack),
                        launcher_attack: 0,
                        elemental_attack: u32::from(*elemental_attack),
                        element: *element,
                        chance: *hit_chance,
                        cap: *max_hit_chance,
                        launcher_bonus: 0,
                    },
                    Some(weapon.clone()),
                    0,
                ),
                ProjectV2RangedWeapon::Wand(magic) | ProjectV2RangedWeapon::Rod(magic) => (
                    // TibiaWiki (fandom) `range` 4 and Crystal items.xml supply the Eldritch
                    // wands' attack ranges; the pinned Canary entries omit this field.
                    match weapon.definition.production_key.as_str() {
                        "oteryn:item.tibia.i36668" | "oteryn:item.tibia.i36669" => 4,
                        _ => magic.range_cells,
                    },
                    RangedDamage::Magic {
                        min: magic.damage_min,
                        max: magic.damage_max,
                        element: magic.element,
                        mana: magic.mana_per_shot,
                    },
                    None,
                    0,
                ),
                ProjectV2RangedWeapon::Ammunition { .. } => continue,
            };
            return Some(Some(Arc::new(RangedLoadout {
                equipment: equipment.clone(),
                weapon: weapon.clone(),
                projectile,
                projectile_min_level,
                ammunition_selection_level: (!quiver_entries.is_empty()
                    && matches!(profile, ProjectV2RangedWeapon::Distance { .. }))
                .then_some(level),
                range,
                consumption: match profile {
                    ProjectV2RangedWeapon::Distance { .. } => Consumption::Always,
                    ProjectV2RangedWeapon::Throwing { .. } => {
                        throwing_consumption(&weapon.definition.production_key)?
                    }
                    _ => Consumption::Never,
                },
                damage,
            })));
        }
        let ReferenceItemField::Known(semantics) = &policy.record().semantics.weapon else {
            if policy.record().semantics.weapon == ReferenceItemField::NotApplicable {
                continue;
            }
            return None;
        };
        match semantics.weapon_type {
            ReferenceItemField::Known(
                ReferenceWeaponType::Shield
                | ReferenceWeaponType::Spellbook
                | ReferenceWeaponType::Ammunition,
            ) => continue,
            // Missing ranged authoring cannot silently turn a weapon into a fist attack.
            ReferenceItemField::Known(
                ReferenceWeaponType::Distance | ReferenceWeaponType::Wand,
            ) => return None,
            _ => return Some(None),
        }
    }
    Some(None)
}

/// Pinned Canary items.xml nested weapon registration. At 47dfd51 these items use
/// WEAPONACTION_NONE and break in the hand; none registers WEAPONACTION_MOVE.
/// Viper star overrides its XML registration in weapons/scripts/viper_star.lua:33.
fn throwing_consumption(key: &str) -> Option<Consumption> {
    Some(match key {
        "oteryn:item.tibia.i2992" => Consumption::Always,
        "oteryn:item.tibia.i1781"
        | "oteryn:item.tibia.i3277"
        | "oteryn:item.tibia.i7378"
        | "oteryn:item.tibia.i17110" => Consumption::Break(3),
        "oteryn:item.tibia.i3287" => Consumption::Break(10),
        "oteryn:item.tibia.i3298" => Consumption::Break(7),
        "oteryn:item.tibia.i3347" => Consumption::Break(6),
        "oteryn:item.tibia.i7366" => Consumption::Break(9),
        "oteryn:item.tibia.i7367" => Consumption::Break(1),
        "oteryn:item.tibia.i7368" => Consumption::Break(33),
        "oteryn:item.tibia.i21158" => Consumption::Break(2),
        "oteryn:item.tibia.i25735" => Consumption::Break(40),
        // Crystal 201189f8 items.xml:49172 registers the Royal Star as a missile.
        "oteryn:item.tibia.i25759" => Consumption::Break(30),
        "oteryn:item.tibia.i22870" | "oteryn:item.tibia.i40535" => Consumption::Never,
        _ => return None,
    })
}

impl RangedLoadout {
    fn uses_launcher_ammunition(&self) -> bool {
        self.projectile
            .as_ref()
            .is_some_and(|projectile| projectile.item_instance_id != self.weapon.item_instance_id)
    }

    pub(super) fn scripted_arrow(&self) -> Option<ScriptedArrow> {
        match self.projectile.as_ref()?.definition.production_key.as_str() {
            "oteryn:item.tibia.i3448" => Some(ScriptedArrow::Poison),
            "oteryn:item.tibia.i3449" => Some(ScriptedArrow::Burst),
            "oteryn:item.tibia.i35901" => Some(ScriptedArrow::Diamond),
            "oteryn:item.tibia.i53168" => Some(ScriptedArrow::Shatterstorm),
            "oteryn:item.tibia.i53169" => Some(ScriptedArrow::Firestorm),
            "oteryn:item.tibia.i53170" => Some(ScriptedArrow::Terrastorm),
            "oteryn:item.tibia.i53171" => Some(ScriptedArrow::Froststorm),
            "oteryn:item.tibia.i53172" => Some(ScriptedArrow::Thunderstorm),
            _ => None,
        }
    }

    pub(super) fn hits_target(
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

    fn mana(&self) -> u32 {
        match self.damage {
            RangedDamage::Magic { mana, .. } => u32::from(mana),
            _ => 0,
        }
    }
    pub(super) fn ready(&self, distance: u32, sight: bool, mana: u32) -> Result<(), ShotRefusal> {
        shot_gate(
            self.range,
            distance,
            sight,
            !matches!(self.damage, RangedDamage::Distance { .. }) || self.projectile.is_some(),
            mana,
            self.mana(),
        )
    }
    pub(super) fn formula(&self) -> Option<(Formula, u32, &'static str)> {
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
    pub(super) fn roll_bounds(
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

    pub(super) fn hit(&self, distance: u32, skill: u32, level: u32, draw: u64) -> Option<bool> {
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
    pub(super) fn split(&self, damage: i64) -> Option<(i64, i64, Element)> {
        match self.scripted_arrow().and_then(ScriptedArrow::element) {
            Some(Element::Physical) => Some((damage, 0, Element::Physical)),
            Some(element) => Some((0, damage, element)),
            None => self.damage.split(damage),
        }
    }

    /// The elemental storm arrow this shot fires, if any.
    fn storm_element(&self) -> Option<Element> {
        self.scripted_arrow()
            .and_then(ScriptedArrow::element)
            .filter(|element| *element != Element::Physical)
    }

    /// Whether the elemental slot holds the shot's only primary damage (wands, rods and
    /// elemental storm arrows).
    pub(super) fn elemental_primary(&self) -> bool {
        matches!(self.damage, RangedDamage::Magic { .. }) || self.storm_element().is_some()
    }

    /// The element of the shot's primary damage, which colours its damage text.
    pub(super) fn primary_element(&self) -> oteryn_protocol_oteryn::damage_element::DamageElement {
        analyser_element(match self.damage {
            RangedDamage::Magic { element, .. } => element,
            RangedDamage::Distance { .. } => self.storm_element().unwrap_or(Element::Physical),
        })
    }
}

impl RangedDamage {
    fn split(self, damage: i64) -> Option<(i64, i64, Element)> {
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
pub(super) enum ShotRefusal {
    OutOfRange,
    NotVisible,
    NoAmmunition,
    NotEnoughMana,
}

fn shot_gate(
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

fn cost_binding(
    before: &crate::spell::cast::PlayerSpellState,
    after: &crate::spell::cast::PlayerSpellState,
) -> crate::durability::spell_items_abi::CastCostBinding {
    use sha2::{Digest, Sha256};
    let digest = |state: &crate::spell::cast::PlayerSpellState| -> [u8; 32] {
        Sha256::new()
            .chain_update(b"oteryn:ranged-cost:v1")
            .chain_update(state.revision().to_be_bytes())
            .chain_update(format!("{:?}", state.vitals()))
            .finalize()
            .into()
    };
    let a = before.vitals();
    let b = after.vitals();
    crate::durability::spell_items_abi::CastCostBinding {
        vitals_revision_before: before.revision(),
        vitals_revision_after: after.revision(),
        mana_before: a.mana,
        mana_after: b.mana,
        soul_before: a.soul,
        soul_after: b.soul,
        cooldowns_before: before.source_cooldown_deadlines(),
        cooldowns_after: after.source_cooldown_deadlines(),
        caster_digest_before: digest(before),
        caster_digest_after: digest(after),
    }
}

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction as items;
use crate::durability::spell_items_abi::{
    SourceCasterOrigin, SpellFieldOrigin, SpellItemOperation, SpellItemTransactionRequest,
};
use crate::durability::spell_owner_commit::{SpellCommitWindow, SpellLanePermit};
use crate::gameplay_transport::actor_spell::{ChannelSpellStates, native_combat_cast};
use crate::gameplay_transport::pvp_live::PreparedPvpTarget;
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_combat_rules::attack::target::{MELEE_RANGE, TargetValidity};

#[derive(Debug, Clone)]
pub(in crate::gameplay_transport) struct PendingShot {
    actor: ExactActorRef,
    session: GameSessionId,
    pub(super) fence: CurrentCharacterItemFence,
    /// The mana that the shot costs its shooter.
    mana: u32,
    request: SpellItemTransactionRequest,
    impact: ShotImpact,
    /// The shooter's claim of [`ChannelAttackStates::claim_shot`] while the shot is being paid.
    in_flight: Option<Arc<()>>,
}

impl PendingShot {
    /// A shot that consumes no item has no durable payment.
    pub(super) fn is_free(&self) -> bool {
        self.request.operations.is_empty()
    }
}

/// The answer of one shot payment.
pub(super) enum ShotPayment {
    Paid,
    /// Proven uncommitted: nothing was paid.
    Refused,
    /// The payment may be durable. The lane resolves it.
    Unknown,
}

#[cfg(test)]
struct ShotReadPause {
    session: GameSessionId,
    entered: tokio::sync::oneshot::Sender<()>,
    resume: tokio::sync::oneshot::Receiver<()>,
}

#[cfg(test)]
thread_local! {
    static PAUSE_SHOT_READ: std::cell::RefCell<Option<ShotReadPause>> = const { std::cell::RefCell::new(None) };
    static PAUSE_SHOT_PAYMENT: std::cell::RefCell<Option<ShotReadPause>> = const { std::cell::RefCell::new(None) };
    static LOSE_SHOT_ACK: std::cell::Cell<Option<GameSessionId>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn lose_shot_ack_for(session: GameSessionId) {
    LOSE_SHOT_ACK.with(|fault| fault.set(Some(session)));
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn pause_shot_read_for(
    session: GameSessionId,
    entered: tokio::sync::oneshot::Sender<()>,
    resume: tokio::sync::oneshot::Receiver<()>,
) {
    PAUSE_SHOT_READ.with(|pause| {
        *pause.borrow_mut() = Some(ShotReadPause {
            session,
            entered,
            resume,
        });
    });
}

/// Holds the payment of the session's next shot before its transaction starts.
#[cfg(test)]
pub(in crate::gameplay_transport) fn pause_shot_payment_for(
    session: GameSessionId,
    entered: tokio::sync::oneshot::Sender<()>,
    resume: tokio::sync::oneshot::Receiver<()>,
) {
    PAUSE_SHOT_PAYMENT.with(|pause| {
        *pause.borrow_mut() = Some(ShotReadPause {
            session,
            entered,
            resume,
        });
    });
}

fn park(attempt: PendingShot) -> Box<dyn std::any::Any + Send> {
    Box::new(native_combat_cast::UnresolvedSpellCommit::Ranged(Box::new(
        attempt,
    )))
}

use crate::foundation::MovementPositionSnapshot;
use oteryn_gameplay_durability::durability::native_world_read::{
    NativeWorldReadError, PreparedProjectileMap,
};

/// Whether `actor` still controls its Character in the session, connection, lease and Channel
/// ownership of `fence`. A pending write fence on the actor refuses it as well.
fn shooter_holds(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: CurrentCharacterItemFence,
) -> bool {
    fence.game_session_id == session
        && states.current_cooldown_transport(actor, session, fence.connection_generation.get())
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
}

/// The players one staged shot may hit. They are captured with the shot under the runtime and
/// spell-state guards; their PvP legality is read without a guard.
pub(super) struct ShotPlayers {
    /// The player the shot aims at. Its refusal costs nothing; another one leaves the blast.
    aimed: Option<ExactActorRef>,
    prepared: Vec<(ExactActorRef, PreparedPvpTarget)>,
}

impl ShotPlayers {
    /// `None` when the aimed player may not be attacked now.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn capture(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        entry: &ActorAttack,
        selected: &SelectedSwing,
        staged: &StagedShot,
        now: SemanticTimeMicros,
    ) -> Option<Self> {
        let aimed = (!runtime.contains_live_creature(selected.target)).then_some(selected.target);
        let mut prepared = Vec::new();
        let others = staged
            .candidates
            .iter()
            .map(|(actor, _)| *actor)
            .filter(|actor| Some(*actor) != aimed && !runtime.contains_live_creature(*actor));
        for actor in aimed.into_iter().chain(others) {
            let player = (!states.player_hidden_from(runtime, entry.actor, actor, now))
                .then(|| {
                    PreparedPvpTarget::capture(
                        runtime,
                        states,
                        room,
                        objects,
                        (entry.actor, entry.session),
                        actor,
                    )
                })
                .flatten();
            match player {
                Some(player) => prepared.push((actor, player)),
                None if aimed == Some(actor) => return None,
                None => {}
            }
        }
        Some(Self { aimed, prepared })
    }

    /// Rechecks the read players under the guards. `false` when the aimed player changed; any
    /// other changed or refused player leaves the blast.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn recheck(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        equipment: &super::drain::PvpEquipment,
        now: SemanticTimeMicros,
        attempt: &mut PendingShot,
    ) -> bool {
        let shooter = attempt.actor;
        let current = |target: ExactActorRef| {
            self.prepared.iter().any(|(actor, player)| {
                *actor == target
                    && player.current_for(runtime, states, room, objects)
                    && !states.player_hidden_from(runtime, shooter, target, now)
                    && equipment
                        .get(&target.placement_identity())
                        .is_none_or(|read| read.matches_runtime(runtime, target))
            })
        };
        if let ShotImpact::Area(targets) = &mut attempt.impact {
            targets.retain(|target| runtime.contains_live_creature(*target) || current(*target));
        }
        self.aimed.is_none_or(current)
    }
}

pub(super) struct StagedShot {
    map: PreparedProjectileMap,
    from: MovementPositionSnapshot,
    to: MovementPositionSnapshot,
    before: PlayerSpellState,
    paid: PlayerSpellState,
    area: Option<(ScriptedArrow, bool)>,
    candidates: Vec<(ExactActorRef, MovementLocalPosition)>,
    projectile: Option<EquippedItem>,
    /// The Ground in memory when the shot was staged.
    facts: Option<Arc<crate::durability::monster_turn_facts::MonsterTurnFacts>>,
}

impl StagedShot {
    #[allow(
        clippy::too_many_arguments,
        reason = "revalidates the shot against each current owner"
    )]
    pub(super) fn current_for(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        entry: &ActorAttack,
        selected: &SelectedSwing,
        fence: CurrentCharacterItemFence,
    ) -> bool {
        self.map.current_for(room, runtime, objects)
            && entry.weapon.as_ref().is_some_and(|weapon| {
                weapon.matches_level(Some(self.before.character_facts().level))
            })
            && selected.swing.lineage.game_session_id() == entry.session
            && shooter_holds(runtime, states, entry.actor, entry.session, fence)
            && states
                .get(runtime, entry.actor, entry.session)
                .is_some_and(|state| {
                    // An open training save holds the build: the shot waits for its answer.
                    state.pending_training_checkpoint().is_none()
                        && state.revision() == self.before.revision()
                        && state.vitals() == self.before.vitals()
                        && state.character_facts().level == self.before.character_facts().level
                })
            && runtime.read_actor_position(entry.actor) == Ok(self.from)
            && runtime.read_actor_position(selected.target) == Ok(self.to)
            && self.area.is_none_or(|(arrow, _)| {
                self.candidates
                    == area_candidates(
                        entry,
                        runtime,
                        room,
                        self.to.position(),
                        arrow.radius() + 1,
                        selected.swing.at,
                    )
            })
    }

    async fn stored_tile(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        authority: &items::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<Option<(native_combat_cast::TileFlags, bool)>, crate::durability::DurabilityError>
    {
        use crate::content::SpellTileLookupError;
        use crate::durability::DurabilityError;
        use native_combat_cast::TileFlags;

        let cells = room.movement_cells();
        let cell = crate::content::LogicalCell {
            x: position.x,
            y: position.y,
            z: i32::from(position.floor),
        };
        if matches!(
            cells.spell_tiles().lookup(cells.scope(), cell),
            Err(SpellTileLookupError::Absent)
        ) {
            return Ok(Some((native_combat_cast::OUTSIDE_MAP, false)));
        }
        match self.map.read_tile(tx, authority, room, position).await {
            Ok(Some((tile, actual))) => Ok(Some((
                TileFlags {
                    projectile: tile.flags().block_projectile
                        || actual.items.iter().any(|i| i.blocks_projectile),
                    solid: tile.flags().block_solid
                        || actual.items.iter().any(|i| i.blocks_movement),
                    floor_change: tile.flags().floor_change,
                    protection: tile.flags().protection_zone,
                    present: tile.ground_present(),
                },
                tile.flags().immovable_block_solid,
            ))),
            Ok(None)
            | Err(
                NativeWorldReadError::MissingTileMetadata
                | NativeWorldReadError::MissingDynamicProjectileFlags,
            ) => Ok(None),
            Err(_) => Err(DurabilityError::Unavailable),
        }
    }
}

include!("ranged/commit.rs");
include!("ranged/damage.rs");

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
