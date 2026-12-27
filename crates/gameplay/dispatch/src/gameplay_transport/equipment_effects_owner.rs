//! EQUIP-0 §3–§4: derive only from the equipment owner and the Channel's pinned content.

use super::super::timed_item_clock::ClockCheckpointError;
use super::super::timed_item_content;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceEquipmentSlot, ReferenceItemField};
use crate::durability::DurabilityError;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::gameplay_transport::{AdmissionRetryBudget, operator_event};
use oteryn_gameplay_combat_rules::attack::AttackConstants;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_combat_rules::resolution::player_defence::{HandDefence, hand_defence};
use oteryn_gameplay_content::content::item_abilities::{
    item_ability_profile, item_offence_modifiers,
};
use oteryn_gameplay_domain::domain::death::EquipmentSlot;
use oteryn_gameplay_items::equipment_effects::{
    EquipmentEffectInput, EquipmentEffects, derive_equipment_effects,
};
use oteryn_gameplay_items::imbuement::{ImbuementBonus, imbuement_bonus};

use std::sync::{Arc, Mutex};

use super::super::imbuement_clock::{FightSource, ImbuementClock, LiveImbuements};
use crate::durability::imbuement::EquippedImbuement;
use crate::spell::cast::{TimedEquipment, TimedEquipmentSource, TimedEquipmentValues};

struct ImbuementProjection {
    live: Arc<LiveImbuements>,
    equipment: EquipmentSnapshot,
    content: Arc<NativeGameplayState>,
    worn: Vec<EquippedImbuement>,
    origin: std::time::Instant,
    #[cfg(test)]
    test_owner_time: Arc<std::sync::atomic::AtomicU64>,
    base: Arc<TimedEquipmentValues>,
    cached: Mutex<(Vec<EquippedImbuement>, Arc<TimedEquipmentValues>)>,
}

impl std::fmt::Debug for ImbuementProjection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImbuementProjection")
            .finish_non_exhaustive()
    }
}

impl ImbuementProjection {
    fn now(&self) -> u64 {
        super::super::monk_save::owner_time(
            self.origin,
            #[cfg(test)]
            &self.test_owner_time,
        )
        .get()
    }
}

impl TimedEquipmentSource for ImbuementProjection {
    fn values(&self) -> Arc<TimedEquipmentValues> {
        let mut worn = self.worn.clone();
        self.live.retain_available(self.now(), &mut worn);
        let mut cached = self
            .cached
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if cached.0 != worn {
            let values = equipment_effects_inner(&self.equipment, &self.content, false, &worn)
                .zip(equipped_offence_inner(
                    &self.equipment,
                    &self.content,
                    &worn,
                ))
                .map(|(effects, offence)| Arc::new(timed_values(effects, offence)));
            *cached = (worn, values.unwrap_or_else(|| self.base.clone()));
        }
        cached.1.clone()
    }

    fn record_pvp_fight(&self, at_us: u64, until_us: u64) {
        self.live.transition(at_us, FightSource::Pvp, until_us);
    }

    fn set_alive(&self, alive: bool) {
        self.live.set_alive(self.now(), alive);
    }
}

fn timed_values(effects: EquipmentEffects, offence: EquippedOffence) -> TimedEquipmentValues {
    TimedEquipmentValues {
        skills: effects.imbuement_skills,
        speed: effects.imbuement_speed,
        protections: effects.protections,
        offence,
    }
}

/// Durable slot codes are neither wire discriminants nor death draw indexes.
pub(in crate::gameplay_transport) fn canonical_slot(
    slot: u8,
) -> Option<(EquipmentSlot, ReferenceEquipmentSlot)> {
    Some(match slot {
        1 => (EquipmentSlot::Head, ReferenceEquipmentSlot::Head),
        7 => (EquipmentSlot::Necklace, ReferenceEquipmentSlot::Amulet),
        9 => (EquipmentSlot::Container, ReferenceEquipmentSlot::Container),
        2 => (EquipmentSlot::Armor, ReferenceEquipmentSlot::Torso),
        5 => (EquipmentSlot::RightHand, ReferenceEquipmentSlot::Weapon),
        6 => (EquipmentSlot::LeftHand, ReferenceEquipmentSlot::Shield),
        3 => (EquipmentSlot::Legs, ReferenceEquipmentSlot::Legs),
        4 => (EquipmentSlot::Feet, ReferenceEquipmentSlot::Feet),
        8 => (EquipmentSlot::Ring, ReferenceEquipmentSlot::Ring),
        10 => (EquipmentSlot::Ammo, ReferenceEquipmentSlot::Extra),
        _ => return None,
    })
}

/// Crystal201189f player.cpp:12772-12787 sums positive item Mantra on six body slots.
/// Ammo, hands and the container do not contribute to Ascetic's mantra total.
pub(in crate::gameplay_transport) fn equipped_mantra(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<u32> {
    use crate::content::{ReferenceModifierParameter, ReferenceSkillModifierKind};
    let mut total = 0_i64;
    for item in &equipment.items {
        if !matches!(item.slot, 1 | 2 | 3 | 4 | 7 | 8) {
            continue;
        }
        let policy = content.item_policy(
            &item.definition.production_key,
            &item.definition.revision_ref,
        )?;
        if let ReferenceItemField::Known(group) = &policy.record().semantics.skill_modifiers
            && let ReferenceItemField::Known(modifiers) = &group.modifiers
        {
            for modifier in modifiers {
                if modifier.kind == ReferenceSkillModifierKind::Mantra
                    && let ReferenceItemField::Known(ReferenceModifierParameter::SignedPoints(
                        points,
                    )) = modifier.parameter
                    && points.0 > 0
                {
                    total = total.checked_add(i64::from(points.0))?;
                }
            }
        }
    }
    u32::try_from(total.max(0)).ok()
}

pub(in crate::gameplay_transport) fn equipment_effects(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<EquipmentEffects> {
    equipment_effects_inner(equipment, content, false, &[])
}

fn equipment_effects_inner(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
    require_known_speed: bool,
    imbuements: &[crate::durability::imbuement::EquippedImbuement],
) -> Option<EquipmentEffects> {
    if equipment.content_digest != content.source_digest() {
        return None;
    }
    let mut imbuement_skills = [0_u32; 8];
    let mut imbuement_speed = 0_i32;
    let inputs = equipment
        .items
        .iter()
        .map(|item| {
            if item.definition.family != "Item" {
                return None;
            }
            let (slot, semantic_slot) = canonical_slot(item.slot)?;
            let policy = content.item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            )?;
            let semantics = &policy.record().semantics;
            let in_own_slot = in_own_slot(semantics, semantic_slot);
            let mut input = EquipmentEffectInput {
                slot,
                definition_key: (
                    &policy.record().production_definition.production_key,
                    &policy.record().production_definition.revision_ref,
                ),
                in_own_slot,
                profile: item_ability_profile(semantics).ok()?,
            };
            // I05: custody keeps a timed ring's inactive form; the worn view's speed and
            // suppression apply (time ring 3053 -> 3090 speed 30, Crystal items.xml:7381-7385;
            // dwarven ring 3097 -> 3099 suppressdrunk, items.xml:7477-7489; power ring
            // 3050 -> 3087 fist +4 (Monk Vocation Update 2025-04-08,
            // TibiaWiki Power Ring history: +6 -> +4) and sword/axe/club rings 3091-3093 -> 3094-3096 skill 4,
            // items.xml:7339-7350, :7422-7457).
            // A speed-only read needs a worn view only for a base with an equip target.
            // The active life-ring reward already carries its own pinned speed profile.
            let worn = if require_known_speed && !timed_item_content::has_equip_target(semantics) {
                item.definition.clone()
            } else {
                timed_item_content::equipped_definition(content, &item.definition)?
            };
            if worn != item.definition {
                use oteryn_gameplay_content::content::item_abilities::ItemAbility;
                let active = content.item_policy(&worn.production_key, &worn.revision_ref)?;
                let active = item_ability_profile(&active.record().semantics).ok()?;
                input
                    .profile
                    .abilities
                    .extend(active.abilities.into_iter().filter(|ability| {
                        matches!(
                            ability,
                            ItemAbility::Speed(_)
                                | ItemAbility::Suppress(_)
                                | ItemAbility::SkillBoost { .. }
                        )
                    }));
            }
            for installed in imbuements
                .iter()
                .filter(|b| b.item == item.item_instance_id && b.remaining_ms > 0)
            {
                use crate::content::ReferenceResistanceKind as Kind;
                use oteryn_gameplay_content::content::item_abilities::{AbilitySkill, ItemAbility};
                if input.contributes_speed()
                    && let Some(bonus) = imbuement_bonus(installed.category, installed.tier)
                {
                    match bonus {
                        ImbuementBonus::Speed(points) if slot == EquipmentSlot::Feet => {
                            imbuement_speed = imbuement_speed.checked_add(points)?;
                        }
                        ImbuementBonus::Skill { skill, points } if !require_known_speed => {
                            let index = match skill {
                                AbilitySkill::Fist => 0,
                                AbilitySkill::Club => 1,
                                AbilitySkill::Sword => 2,
                                AbilitySkill::Axe => 3,
                                AbilitySkill::Distance => 4,
                                AbilitySkill::Shield => 5,
                                AbilitySkill::MagicLevel => 7,
                            };
                            imbuement_skills[index] =
                                imbuement_skills[index].checked_add(points)?;
                        }
                        _ => {}
                    }
                }
                if require_known_speed {
                    continue;
                }
                // Durable categories are the native catalogue family minus one.
                let element = match installed.category {
                    2 => Kind::Death,
                    3 => Kind::Earth,
                    4 => Kind::Energy,
                    5 => Kind::Fire,
                    6 => Kind::Holy,
                    7 => Kind::Ice,
                    _ => continue,
                };
                let tier = usize::from(installed.tier.checked_sub(1)?);
                let amounts = if element == Kind::Death {
                    [2, 5, 10]
                } else {
                    [3, 8, 15]
                };
                input.profile.abilities.push(ItemAbility::Protection {
                    element,
                    percent: crate::content::ReferenceRationalPercent {
                        numerator: *amounts.get(tier)?,
                        denominator: 1,
                    },
                    field_only: false,
                });
            }
            if require_known_speed && input.contributes_speed() {
                policy.record().attributes.speed_bonus?;
            }
            Some(input)
        })
        .collect::<Option<Vec<_>>>()?;
    let mut effects = derive_equipment_effects(inputs)?;
    effects.imbuement_skills = imbuement_skills;
    effects.imbuement_speed = imbuement_speed;
    Some(effects)
}

fn in_own_slot(
    semantics: &crate::content::ReferenceItemSemantics,
    semantic_slot: ReferenceEquipmentSlot,
) -> bool {
    matches!(&semantics.equipment, ReferenceItemField::Known(group)
    if matches!(&group.patterns, ReferenceItemField::Known(patterns)
        if patterns.iter().any(|pattern| match pattern.primary_slot {
            ReferenceItemField::Known(primary) => primary == semantic_slot
                || matches!((primary, semantic_slot), (ReferenceEquipmentSlot::Weapon, ReferenceEquipmentSlot::Shield) | (ReferenceEquipmentSlot::Shield, ReferenceEquipmentSlot::Weapon)),
            _ => false,
        })))
}

/// ENERGY-RING-1: only a mana-shield marker on the active form of a worn ring counts.
/// Backpack custody, another slot and inactive forms never grant the contribution.
pub(in crate::gameplay_transport) fn equipped_mana_shield(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<bool> {
    use crate::content::{ReferenceModifierParameter, ReferenceSkillModifierKind};
    if equipment.content_digest != content.source_digest() {
        return None;
    }
    let Some(item) = equipment.items.iter().find(|item| item.slot == 8) else {
        return Some(false);
    };
    if item.definition.family != "Item" {
        return None;
    }
    let active = super::super::timed_item_content::equipped_definition(content, &item.definition)?;
    let policy = content.item_policy(&active.production_key, &active.revision_ref)?;
    let semantics = &policy.record().semantics;
    if !in_own_slot(semantics, ReferenceEquipmentSlot::Ring) {
        return Some(false);
    }
    Some(
        matches!(&semantics.skill_modifiers, ReferenceItemField::Known(group)
        if matches!(&group.modifiers, ReferenceItemField::Known(modifiers)
            if modifiers.iter().any(|modifier| modifier.kind == ReferenceSkillModifierKind::ManaShield
                && modifier.parameter == ReferenceItemField::Known(ReferenceModifierParameter::Boolean(true))))),
    )
}

/// I05-r2 (Crystal movement.cpp:647-650): any worn item in its own slot whose worn form has
/// INVISIBILITY true. `None` for the same unreadable equipment `equipment_effects` refuses.
pub(in crate::gameplay_transport) fn equipped_invisibility(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<Vec<[u8; 16]>> {
    use crate::content::{ReferenceModifierParameter, ReferenceSkillModifierKind};
    if equipment.content_digest != content.source_digest() {
        return None;
    }
    let mut sources = Vec::new();
    for item in &equipment.items {
        if item.definition.family != "Item" {
            return None;
        }
        let (_, semantic_slot) = canonical_slot(item.slot)?;
        let Some(active) =
            super::super::timed_item_content::equipped_definition(content, &item.definition)
        else {
            continue;
        };
        let policy = content.item_policy(&active.production_key, &active.revision_ref)?;
        let semantics = &policy.record().semantics;
        if !in_own_slot(semantics, semantic_slot) {
            continue;
        }
        if matches!(&semantics.skill_modifiers, ReferenceItemField::Known(group)
            if matches!(&group.modifiers, ReferenceItemField::Known(modifiers)
                if modifiers.iter().any(|modifier| modifier.kind == ReferenceSkillModifierKind::Invisibility
                    && modifier.parameter == ReferenceItemField::Known(ReferenceModifierParameter::Boolean(true)))))
        {
            sources.push(item.item_instance_id);
        }
    }
    Some(sources)
}

/// I05-r1 (Crystal movement.cpp:664-685): one regeneration per worn item in its own slot,
/// read from the worn (active) form. Ammo/Extra, the hands and the container count only when
/// the item is in its own slot. `None` for the same unreadable equipment that
/// `equipment_effects` refuses.
pub(in crate::gameplay_transport) fn equipped_regeneration(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<Vec<oteryn_gameplay_progression::regeneration::WornRegeneration>> {
    use crate::content::{ReferenceModifierParameter as Parameter, ReferenceSkillModifierKind};
    use oteryn_gameplay_progression::regeneration::{EquipmentRegeneration, WornRegeneration};

    if equipment.content_digest != content.source_digest() {
        return None;
    }
    let mut items: Vec<_> = equipment.items.iter().collect();
    items.sort_by_key(|item| item.slot);
    let mut worn = Vec::new();
    for item in items {
        if item.definition.family != "Item" {
            return None;
        }
        let (_, semantic_slot) = canonical_slot(item.slot)?;
        let Some(active) =
            super::super::timed_item_content::equipped_definition(content, &item.definition)
        else {
            continue;
        };
        let policy = content.item_policy(&active.production_key, &active.revision_ref)?;
        let semantics = &policy.record().semantics;
        if !in_own_slot(semantics, semantic_slot) {
            continue;
        }
        let mut regeneration = EquipmentRegeneration {
            health_gain: 0,
            health_ticks_ms: 0,
            mana_gain: 0,
            mana_ticks_ms: 0,
        };
        if let ReferenceItemField::Known(group) = &semantics.skill_modifiers
            && let ReferenceItemField::Known(modifiers) = &group.modifiers
        {
            let gain = |kind| {
                modifiers.iter().find_map(|modifier| {
                    match (modifier.kind == kind, &modifier.parameter) {
                        (true, ReferenceItemField::Known(Parameter::SignedPoints(value))) => {
                            u32::try_from(value.0).ok()
                        }
                        _ => None,
                    }
                })
            };
            let ticks = |kind| {
                modifiers.iter().find_map(|modifier| {
                    match (modifier.kind == kind, &modifier.parameter) {
                        (true, ReferenceItemField::Known(Parameter::Milliseconds(value))) => {
                            Some(u32::try_from(value.0).unwrap_or(u32::MAX))
                        }
                        _ => None,
                    }
                })
            };
            if let Some(value) = gain(ReferenceSkillModifierKind::HealthGain) {
                regeneration.health_gain = value;
            }
            if let Some(value) = ticks(ReferenceSkillModifierKind::HealthTicks) {
                regeneration.health_ticks_ms = value;
            }
            if let Some(value) = gain(ReferenceSkillModifierKind::ManaGain) {
                regeneration.mana_gain = value;
            }
            if let Some(value) = ticks(ReferenceSkillModifierKind::ManaTicks) {
                regeneration.mana_ticks_ms = value;
            }
        }
        if (regeneration.health_gain > 0 && regeneration.health_ticks_ms > 0)
            || (regeneration.mana_gain > 0 && regeneration.mana_ticks_ms > 0)
        {
            worn.push(WornRegeneration {
                slot: item.slot,
                item: item.item_instance_id,
                timed: super::super::timed_item_content::facts(content, &item.definition)
                    .is_some_and(|(definition, _)| definition.full.remaining_ms().is_some()),
                regeneration,
            });
        }
    }
    Some(worn)
}

/// ARMOR-MITIGATION-1 (`Player::getArmor`): the armor of the items worn in their own head,
/// necklace, torso, legs, feet, ring and ammo slots; the hands and the container never count.
/// An item whose armor is not known contributes nothing; a negative armor value contributes
/// nothing. `None` for the same unreadable equipment [`equipment_effects`] refuses.
pub(in crate::gameplay_transport) fn equipped_armor(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<u32> {
    if equipment.content_digest != content.source_digest() {
        return None;
    }
    equipment.items.iter().try_fold(0_u32, |total, item| {
        if item.definition.family != "Item" {
            return None;
        }
        let (slot, semantic_slot) = canonical_slot(item.slot)?;
        let policy = content.item_policy(
            &item.definition.production_key,
            &item.definition.revision_ref,
        )?;
        let semantics = &policy.record().semantics;
        let worn = !matches!(
            slot,
            EquipmentSlot::RightHand | EquipmentSlot::LeftHand | EquipmentSlot::Container
        ) && in_own_slot(semantics, semantic_slot);
        let armor = match &semantics.protection {
            ReferenceItemField::Known(protection) if worn => match protection.armor {
                ReferenceItemField::Known(points) => u32::try_from(points.0).unwrap_or(0),
                _ => 0,
            },
            _ => 0,
        };
        Some(total.saturating_add(armor))
    })
}

/// SHIELD-DEFENCE-1 (`Player::getShieldAndWeapon`, `Player::getDefense`): what the hands
/// defend with. `None` for the same unreadable equipment [`equipment_effects`] refuses;
/// `Some(None)` while a held item's weapon facts are not known, so the hands defend with nothing.
pub(in crate::gameplay_transport) fn equipped_defence(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<Option<HandDefence>> {
    if equipment.content_digest != content.source_digest() {
        return None;
    }
    let constants = AttackConstants::checked_in()?;
    Some(hand_defence(content, constants, |slot| {
        equipment
            .items
            .iter()
            .find(|item| item.slot == slot && item.definition.family == "Item")
            .map(|item| {
                (
                    item.definition.production_key.as_str(),
                    item.definition.revision_ref.as_str(),
                )
            })
    }))
}

/// Read hand identities before the block-defence owner discards real-shield and
/// two-hand distinctions (Crystal player.cpp:3868-3879, player_wheel.cpp:4090-4115).
fn equipped_wheel_hands(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<crate::spell::cast::WheelEquipment> {
    use crate::content::ReferenceWeaponType;
    use crate::spell::cast::{WheelEquipment, WheelHand};
    if equipment.content_digest != content.source_digest() {
        return None;
    }
    let hand = |slot| -> Option<Option<WheelHand>> {
        let Some(item) = equipment.items.iter().find(|item| item.slot == slot) else {
            return Some(None);
        };
        if item.definition.family != "Item" {
            return None;
        }
        let policy = content.item_policy(
            &item.definition.production_key,
            &item.definition.revision_ref,
        )?;
        let semantics = &policy.record().semantics;
        let quiver = crate::durability::item_loop_move::ItemLoopContent::is_quiver(
            &super::super::item_ref_admission::NativeItemWeights(content),
            &item.definition,
        );
        let weapon = match &semantics.weapon {
            ReferenceItemField::Known(weapon) => weapon,
            ReferenceItemField::NotApplicable => {
                return Some(Some(WheelHand {
                    secondary_shield: quiver,
                    ..Default::default()
                }));
            }
            _ if quiver => {
                return Some(Some(WheelHand {
                    secondary_shield: true,
                    ..Default::default()
                }));
            }
            _ => return None,
        };
        let (ReferenceItemField::Known(kind), ReferenceItemField::Known(defense)) =
            (&weapon.weapon_type, &weapon.defense)
        else {
            return None;
        };
        // Crystal's ItemType initializes extraDefense to zero (items.hpp:305).
        let extra_defense = match weapon.extra_defense {
            ReferenceItemField::Known(points) => points.0,
            ReferenceItemField::Unknown | ReferenceItemField::NotApplicable => 0,
            ReferenceItemField::Conflict => return None,
        };
        let two_handed = match &semantics.equipment {
            ReferenceItemField::Known(equipment) => match &equipment.patterns {
                ReferenceItemField::Known(patterns) => {
                    let mut two_handed = false;
                    for pattern in patterns {
                        match &pattern.additional_reserved_slots {
                            ReferenceItemField::Known(slots) => {
                                two_handed |= slots.iter().any(|slot| {
                                    matches!(
                                        slot,
                                        ReferenceEquipmentSlot::Weapon
                                            | ReferenceEquipmentSlot::Shield
                                    )
                                })
                            }
                            ReferenceItemField::NotApplicable => {}
                            _ => return None,
                        }
                    }
                    two_handed
                }
                _ => return None,
            },
            _ => return None,
        };
        let ammunition = match &weapon.ammunition {
            ReferenceItemField::Known(ammo) => Some(*ammo),
            ReferenceItemField::NotApplicable => None,
            _ if !matches!(kind, ReferenceWeaponType::Distance) => None,
            _ => return None,
        };
        Some(Some(WheelHand {
            defense: defense.0,
            extra_defense,
            real_shield: *kind == ReferenceWeaponType::Shield,
            secondary_shield: quiver || *kind == ReferenceWeaponType::Spellbook,
            two_handed,
            battle_melee: matches!(
                kind,
                ReferenceWeaponType::Club | ReferenceWeaponType::Sword | ReferenceWeaponType::Axe
            ),
            ammunition,
        }))
    };
    Some(WheelEquipment {
        weapon_hand: hand(5)?,
        shield_hand: hand(6)?,
        ..Default::default()
    })
}

/// PARITY-EQUIP-MODIFIERS-1 (`Player::getSkillLevel` over `abilities.skills`): the critical hit
/// and leech skills of the items in their own slot, summed per skill and clamped to the skill
/// range. A timed item and the ammo slot contribute nothing, as for every EQUIP-0 ability. `None`
/// for the same unreadable equipment [`equipment_effects`] refuses.
pub(in crate::gameplay_transport) fn equipped_offence(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<EquippedOffence> {
    equipped_offence_inner(equipment, content, &[])
}

fn equipped_offence_inner(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
    imbuements: &[crate::durability::imbuement::EquippedImbuement],
) -> Option<EquippedOffence> {
    if equipment.content_digest != content.source_digest() {
        return None;
    }
    let mut weapon_tier = 0;
    let mut helmet_tier = 0;
    let mut armor_tier = 0;
    let mut legs_tier = 0;
    let mut boots_tier = 0;
    let mut conversion = None;
    let mut vibrancy = 0;
    let mut sums = [0_i64; 7];
    let mut shots = std::collections::BTreeMap::<u16, i64>::new();
    for item in &equipment.items {
        if item.definition.family != "Item" {
            return None;
        }
        let (slot, semantic_slot) = canonical_slot(item.slot)?;
        let policy = content.item_policy(
            &item.definition.production_key,
            &item.definition.revision_ref,
        )?;
        let semantics = &policy.record().semantics;
        if item.tier > 0 {
            let facts = oteryn_gameplay_items::item_ref_admission::generation_item_facts(
                content,
                &item.definition,
            )
            .ok()?;
            crate::domain::forge::ForgeItemShape::from_content(
                &facts,
                policy.record().authoring.forge,
                crate::domain::forge::ItemTier::new(item.tier)?,
            )
            .ok()?;
        }

        match slot {
            EquipmentSlot::Head if in_own_slot(semantics, semantic_slot) => helmet_tier = item.tier,
            EquipmentSlot::Armor if in_own_slot(semantics, semantic_slot) => armor_tier = item.tier,
            EquipmentSlot::Legs if in_own_slot(semantics, semantic_slot) => legs_tier = item.tier,
            EquipmentSlot::Feet if in_own_slot(semantics, semantic_slot) => boots_tier = item.tier,
            _ => {}
        }
        // The weapon hand is slot 5; a quiver or shield in the other hand has no onslaught.
        if matches!(item.slot, 5 | 6)
            && matches!(&semantics.weapon, ReferenceItemField::Known(weapon)
            if matches!(weapon.weapon_type, ReferenceItemField::Known(kind) if !matches!(kind, crate::content::ReferenceWeaponType::Shield)))
        {
            weapon_tier = weapon_tier.max(item.tier);
        }
        if item_ability_profile(semantics).ok()?.timed
            || slot == EquipmentSlot::Ammo
            || !in_own_slot(semantics, semantic_slot)
        {
            continue;
        }
        for installed in imbuements
            .iter()
            .filter(|b| b.item == item.item_instance_id && b.remaining_ms > 0)
        {
            let tier = usize::from(installed.tier.checked_sub(1)?);
            use crate::content::ProjectV2RangedElement as E;
            if (20..=24).contains(&installed.category) && matches!(item.slot, 5 | 6) {
                // A retained row can outlive its item's allowance in the pinned content.
                let allowed = super::super::imbuement::allowance(&semantics.imbuement).is_some_and(
                    |allowance| {
                        installed.slot < allowance.slot_count
                            && allowance.offers.iter().any(|offer| {
                                offer.family == installed.category + 1
                                    && offer.tier == installed.tier
                            })
                    },
                );
                if !allowed {
                    continue;
                }
                let element = match installed.category {
                    20 => E::Fire,
                    21 => E::Earth,
                    22 => E::Ice,
                    23 => E::Energy,
                    _ => E::Death,
                };
                conversion = Some((element, *[10, 25, 50].get(tier)?));
                continue;
            }
            if matches!(installed.category, 12 | 25) && item.slot == 4 {
                vibrancy = vibrancy.max(*[15, 25, 50].get(tier)?);
                continue;
            }
            let values = match installed.category {
                0 => [500, *[500, 1500, 4000].get(tier)?, 0, 0],
                10 => [0, 0, *[500, 1000, 2500].get(tier)?, 0],
                11 => [0, 0, 0, *[300, 500, 800].get(tier)?],
                _ => continue,
            };
            for (sum, value) in sums.iter_mut().zip(values) {
                *sum = sum.saturating_add(value);
            }
        }
        let offence = item_offence_modifiers(semantics);
        for (sum, value) in sums.iter_mut().zip([
            offence.critical_chance,
            offence.critical_damage,
            offence.life_leech,
            offence.mana_leech,
            offence.cleave,
            offence.reflect_percent,
            offence.reflect_flat,
        ]) {
            *sum = sum.saturating_add(value);
        }
        for (range, damage) in offence.perfect_shot {
            let sum = shots.entry(range).or_default();
            *sum = sum.saturating_add(damage);
        }
    }
    let mut offence = EquippedOffence::from_sums(sums[0], sums[1], sums[2], sums[3]);
    offence.elemental_conversion = conversion;
    offence.paralysis_deflection_percent = vibrancy;
    offence.cleave = u64::try_from(sums[4].max(0)).ok()?;
    offence.reflect_percent = u64::try_from(sums[5].max(0)).ok()?;
    offence.reflect_flat = u32::try_from(sums[6].clamp(0, i64::from(u32::MAX))).ok()?;
    offence.perfect_shot = shots;
    offence.weapon_tier = weapon_tier;
    offence.helmet_tier = helmet_tier;
    offence.armor_tier = armor_tier;
    offence.legs_tier = legs_tier;
    offence.boots_tier = boots_tier;
    Some(offence)
}

/// The 413 equippable production profiles have known zero raw speed. The two potion profiles
/// (i266, i285) have unknown native attributes and are never equippable, so never contribute.
/// Preserve unavailable speed on contributors; the raw value never supplies a sum.
pub(in crate::gameplay_transport) fn speed_term(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<i32> {
    i32::try_from(equipment_effects_inner(equipment, content, true, &[])?.speed).ok()
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static ADMISSION_IMBUEMENT_CHECKOUT:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// Speed from the qualified worn read. Resolve the imbuement cutoff when the
/// recipient uses the read, including after any intervening awaits.
pub(in crate::gameplay_transport) struct WornEquipmentSpeed {
    base: i32,
    swiftness: Vec<(String, i32)>,
    availability: super::super::imbuement_clock::ImbuementAvailability,
}

impl WornEquipmentSpeed {
    pub(in crate::gameplay_transport) fn current(&self) -> i64 {
        i64::from(self.base)
            + self
                .swiftness
                .iter()
                .filter(|(occurrence, _)| !self.availability.is_suspended(occurrence))
                .map(|(_, points)| i64::from(*points))
                .sum::<i64>()
    }
}

pub(in crate::gameplay_transport) fn speed_term_with_imbuements(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
    imbuements: &[EquippedImbuement],
    availability: super::super::imbuement_clock::ImbuementAvailability,
) -> Option<WornEquipmentSpeed> {
    let base = speed_term(equipment, content)?;
    let swiftness = imbuements
        .iter()
        .filter(|row| row.category == 9 && row.remaining_ms > 0)
        .map(|row| {
            let effects =
                equipment_effects_inner(equipment, content, true, std::slice::from_ref(row))?;
            Some((
                sqlx::types::Uuid::from_bytes(row.occurrence).to_string(),
                effects.imbuement_speed,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(WornEquipmentSpeed {
        base,
        swiftness,
        availability,
    })
}

/// Equipment effects and the owner snapshot one admission installs.
pub(in crate::gameplay_transport) type AdmissionEffects = (
    EquipmentEffects,
    u32,
    Option<HandDefence>,
    bool,
    EquippedOffence,
    EquipmentSnapshot,
    Vec<EquippedImbuement>,
);

/// A first-entry checkout waits at the failing dependency instead of replaying placement preparation.
async fn read_effects_dependency<T, E, F, Fut>(
    budget: Option<&AdmissionRetryBudget<'_>>,
    stage: &'static str,
    mut read: F,
) -> Result<T, ClockCheckpointError>
where
    E: Into<ClockCheckpointError>,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    use crate::durability::CheckoutOutcome;
    let Some(budget) = budget else {
        return read().await.map_err(Into::into);
    };
    let mut logged = false;
    loop {
        match ClockCheckpointError::classify(read().await.map_err(Into::into)) {
            CheckoutOutcome::Acquired(value) => return Ok(value),
            CheckoutOutcome::Failed(error) => return Err(error),
            CheckoutOutcome::Busy(busy) => {
                if !logged {
                    logged = true;
                    operator_event(&format!(
                        "event=admission_equipment_effects_wait stage={stage} kind=holder_busy"
                    ));
                }
                if !budget
                    .retries_unavailable(super::super::connection::AdmissionRefusal::Unavailable)
                    .await
                {
                    return Err(DurabilityError::HolderBusy(busy).into());
                }
            }
        }
    }
}

/// EQUIP-0 §4: read under the caller's spell lane, before its runtime lock.
impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn read_admission_effects(
        &self,
        session: crate::foundation::GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        self.read_admission_effects_within(session, None).await
    }

    /// The same effects for a display that follows no write of its own. A proven copy holds the
    /// equipment and its imbuements, and the live owner holds the proficiency tracks. Every
    /// other caller reads right after its own write, where only the stored rows are current.
    pub(in crate::gameplay_transport) async fn read_displayed_effects(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        let tracked = self.proficiency_catalogue.is_none()
            || self
                .states
                .proficiencies
                .lock()
                .is_ok_and(|sessions| sessions.contains_key(&session));
        if tracked
            && let Some(native) = self
                .active_generation
                .and_then(|active| active.native_gameplay())
            && let Some(copy) = self.worn_copy(actor, session).await
            && copy.equipment().content_digest == native.source_digest()
        {
            return self
                .project_equipment_effects(
                    session,
                    copy.equipment().clone(),
                    native,
                    copy.imbuements().to_vec(),
                )
                .map(Some);
        }
        self.read_admission_effects(session).await
    }

    pub(in crate::gameplay_transport) async fn read_admission_effects_within(
        &self,
        session: crate::foundation::GameSessionId,
        entry: Option<(&AdmissionRetryBudget<'_>, CurrentCharacterGameplayFence)>,
    ) -> Result<Option<AdmissionEffects>, ()> {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        let (equipment, fence) = match entry {
            // One snapshot proves the session and reads its equipment.
            Some((budget, expected)) => {
                let digest = native.source_digest();
                super::require_pinned_equipment(self, &expected.item_fence()).await?;
                let read = read_effects_dependency(Some(budget), "equipment_snapshot", || {
                    self.root.observe_movement_equipment(
                        self.character,
                        self.holder,
                        session,
                        digest,
                    )
                })
                .await
                .map_err(|_| ())?;
                if *read.fence() != expected.item_fence() {
                    return Err(());
                }
                let read = self.states.owner_copies.worn_read(read);
                (read.equipment().clone(), expected)
            }
            None => {
                let equipment = super::read_current_equipment(self, session)
                    .await
                    .ok_or(())?;
                let fence = self
                    .current_quest_fence_durable(session)
                    .await
                    .map_err(|_| ())?
                    .ok_or(())?;
                (equipment, fence)
            }
        };
        let budget = entry.map(|(budget, _)| budget);
        self.equipment_effects_from_snapshot(session, equipment, fence, native, None, budget)
            .await
            .map(Some)
            .map_err(|error| self.observe_clock_refusal(error))
    }

    pub(in crate::gameplay_transport) async fn read_house_admission_effects(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<Option<AdmissionEffects>, ()> {
        self.read_house_equipment_effects(actor, session, fence, false)
            .await
            .map_err(|error| self.observe_clock_refusal(error))
    }

    pub(in crate::gameplay_transport) async fn read_house_equipment_effects(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        clock: bool,
    ) -> Result<Option<AdmissionEffects>, ClockCheckpointError> {
        let Some(native) = self.active_generation.and_then(|a| a.native_gameplay()) else {
            return Ok(None);
        };
        let current = self
            .current_quest_fence_durable(session)
            .await?
            .filter(|current| current.item_fence() == fence)
            .ok_or_else(|| ClockCheckpointError::rejected("house effects fence"))?;
        let equipment = super::read_house_equipment_for(self, actor, session, fence, clock).await?;
        self.equipment_effects_from_snapshot(
            session,
            equipment,
            current,
            native,
            Some(*self.channel_id.as_bytes()),
            None,
        )
        .await
        .map(Some)
    }

    /// Only the retained native Death return calls this lifecycle reader.
    /// Its exact Channel successor may be Active or Reconnectable; the durable
    /// equipment owner independently re-proves its session, lease and scope.
    pub(in crate::gameplay_transport) async fn read_activity_death_effects(
        &self,
        expected: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<Option<AdmissionEffects>, ()> {
        if !matches!(
            expected.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) {
            return Err(());
        }
        self.read_fenced_equipment_effects(expected)
            .await
            .map_err(|error| self.observe_clock_refusal(error))
    }

    /// The authoritative clock can refresh effects during reconnect grace.
    pub(in crate::gameplay_transport) async fn read_fenced_equipment_effects(
        &self,
        expected: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<Option<AdmissionEffects>, ClockCheckpointError> {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        let retry = super::super::AdmissionRetryBudget::for_command(self.root);
        let fence = retry
            .retry_durability("equipment_effects_fence", || {
                self.current_quest_fence_durable(expected.game_session_id)
            })
            .await?
            .ok_or_else(|| ClockCheckpointError::rejected("equipment effects fence"))?;
        if fence.item_fence() != expected {
            return Err(ClockCheckpointError::rejected(
                "equipment effects fence changed",
            ));
        }
        {
            let runtime = self.runtime.lock().await;
            runtime
                .owner_fence()
                .map_err(|_| ClockCheckpointError::rejected("equipment effects owner"))?;
            if runtime.binding().runtime_scope() != expected.runtime_scope
                || runtime.binding().scope_generation() != expected.scope_ownership_generation
                || runtime.content_pin().server_artifact_digest() != native.source_digest()
            {
                return Err(ClockCheckpointError::rejected("equipment effects scope"));
            }
        }
        let equipment = self
            .read_clock_channel_equipment(expected, native.source_digest())
            .await?;
        self.equipment_effects_from_snapshot(
            expected.game_session_id,
            equipment,
            fence,
            native,
            None,
            None,
        )
        .await
        .map(Some)
    }

    async fn equipment_effects_from_snapshot(
        &self,
        session: crate::foundation::GameSessionId,
        equipment: EquipmentSnapshot,
        fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
        native: &NativeGameplayState,
        house_origin: Option<[u8; 16]>,
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Result<AdmissionEffects, ClockCheckpointError> {
        read_effects_dependency(budget, "equipment_proficiency", || {
            self.load_proficiency_equipment(session, &equipment)
        })
        .await?;
        #[cfg(test)]
        if let Ok(proceed) = ADMISSION_IMBUEMENT_CHECKOUT.try_with(std::sync::Arc::clone) {
            proceed.0.notify_one();
            proceed.1.notified().await;
        }
        let imbuements = read_effects_dependency(budget, "equipment_worn_imbuements", || async {
            match house_origin {
                Some(origin) => {
                    self.root
                        .read_house_worn_imbuements(self.character, self.holder, fence, origin)
                        .await
                }
                // Only a first entry brings a budget.
                None if budget.is_some() => {
                    self.root
                        .observe_worn_imbuements(self.character, self.holder, fence)
                        .await
                }
                None => {
                    self.root
                        .read_worn_imbuements(self.character, self.holder, fence)
                        .await
                }
            }
        })
        .await?;
        self.project_equipment_effects(session, equipment, native, imbuements)
            .map_err(|()| ClockCheckpointError::rejected("equipment effects projection"))
    }

    fn observe_clock_refusal(&self, error: ClockCheckpointError) {
        use crate::durability::CheckoutOutcome;
        match ClockCheckpointError::classify::<()>(Err(error)) {
            CheckoutOutcome::Busy(busy) => super::super::flag_busy(busy),
            CheckoutOutcome::Failed(error) => error.report(),
            CheckoutOutcome::Acquired(()) => {}
        }
    }

    pub(in crate::gameplay_transport) fn project_equipment_effects(
        &self,
        session: crate::foundation::GameSessionId,
        equipment: EquipmentSnapshot,
        native: &NativeGameplayState,
        imbuements: Vec<EquippedImbuement>,
    ) -> Result<AdmissionEffects, ()> {
        let mut available = imbuements.clone();
        if let Some(clock) = self.states.timed_items.imbuement_clocks().get(&session) {
            clock.retain_available_imbuements(self.owner_now().get(), &mut available);
        }
        let effects = equipment_effects_inner(&equipment, native, false, &available).ok_or(())?;
        let armor = equipped_armor(&equipment, native).ok_or(())?;
        let defence = equipped_defence(&equipment, native).ok_or(())?;
        let mana_shield = equipped_mana_shield(&equipment, native).ok_or(())?;
        let offence = equipped_offence_inner(&equipment, native, &available).ok_or(())?;
        Ok((
            effects,
            armor,
            defence,
            mana_shield,
            offence,
            equipment,
            imbuements,
        ))
    }

    fn prepare_live_imbuements(
        &self,
        session: crate::foundation::GameSessionId,
        equipment: &EquipmentSnapshot,
        worn: Vec<EquippedImbuement>,
    ) -> Option<(TimedEquipment, Arc<LiveImbuements>)> {
        let now = self.owner_now().get();
        let timed = &self.states.timed_items;
        let live = {
            let mut clocks = timed.imbuement_clocks();
            if worn.is_empty() && !clocks.contains_key(&session) {
                return None;
            }
            let revision = timed.next_imbuement_revision();
            let clock = clocks
                .entry(session)
                .or_insert_with(|| ImbuementClock::new(now, revision));
            clock.observe(now, Some(worn.clone()));
            clock.refresh_equipment = false;
            clock.revision = revision;
            clock.live.clone()
        };
        if worn.iter().all(|row| row.category == 8) {
            return None;
        }
        let content = self.active_generation?.shared_native_gameplay()?;
        let effects = equipment_effects(equipment, &content)?;
        let offence = equipped_offence(equipment, &content)?;
        let base = Arc::new(timed_values(effects, offence));
        let projection = ImbuementProjection {
            live: live.clone(),
            worn,
            equipment: equipment.clone(),
            content,
            origin: self.clock_origin,
            #[cfg(test)]
            test_owner_time: self.states.test_owner_time.clone(),
            cached: Mutex::new((Vec::new(), base.clone())),
            base,
        };
        Some((TimedEquipment(Arc::new(projection)), live))
    }

    /// `effects`, or those of the gear that an equip from memory has put on since their read. The
    /// caller holds the runtime, and such an equip shows its own effects under it.
    fn of_worn_now(
        &self,
        session: crate::foundation::GameSessionId,
        effects: AdmissionEffects,
    ) -> Option<AdmissionEffects> {
        let worn = &self.states.owner_copies;
        let now = worn.wears(session, effects.5.clone());
        if now == effects.5 {
            return Some(effects);
        }
        let native = self.active_generation?.native_gameplay()?;
        self.project_equipment_effects(session, now, native, effects.6)
            .ok()
    }

    /// The caller holds the spell lane and runtime; publish equipment before its effects.
    pub(in crate::gameplay_transport) async fn install_admission_suppressions(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> Option<()> {
        let effects = match effects {
            Some(effects) => Some(self.of_worn_now(session, effects)?),
            None => None,
        };
        if let Some((effects, armor, defence, mana_shield, offence, equipment, imbuements)) =
            effects
        {
            self.install_proficiency_equipment(runtime, actor, session, &equipment)
                .await?;
            let native = self.active_generation?.native_gameplay()?;
            let mantra = equipped_mantra(&equipment, native)?;
            let wheel_hands = equipped_wheel_hands(&equipment, native);
            let (proficiency_weapon, proficiency_defense, proficiency_shield_modifier) =
                self.equipped_proficiency_defense(session, &equipment)?;
            let mut states = self.states.spell_states.lock().await;
            let until = super::super::pvp_live::logout_deadline(&states, actor, session);
            let state = states.get_mut(runtime, actor, session)?;
            let timed = self.prepare_live_imbuements(session, &equipment, imbuements);
            if let Some((_, live)) = &timed {
                let now = self.owner_now();
                live.set_alive(now.get(), state.vitals().health > 0);
                self.states
                    .attack
                    .lock()
                    .await
                    .bind_imbuement_fight(runtime, actor, session, now, live);
                if let Some(until) = until {
                    live.transition(now.get(), FightSource::Pvp, until.get());
                }
            }
            install_worn_conditions(state, &equipment, native)?;
            state.install_equipped_wear(self.prepare_equipped_wear(session, &equipment, native)?);
            state.install_wheel_equipment(wheel_hands);
            state.install_wheel_proficiency(
                proficiency_weapon.as_deref(),
                proficiency_defense,
                proficiency_shield_modifier,
            );
            state.install_timed_equipment(timed.map(|(projection, _)| projection));
            install_prepared_effects(state, effects, armor, defence, mana_shield, offence, mantra);
            drop(states);
            let attack = self.states.attack.lock().await;
            attack
                .kills()
                .1
                .lock()
                .ok()?
                .install_equipment(runtime, actor, session, equipment);
        }
        Some(())
    }
    /// House admission reuses the exact equipment interpretation after explicit
    /// current custody proof. Generic Channel projection remains closed.
    pub(in crate::gameplay_transport) async fn install_house_admission_suppressions(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        effects: Option<AdmissionEffects>,
    ) -> Option<()> {
        if let Some((effects, armor, defence, mana_shield, offence, equipment, imbuements)) =
            effects
        {
            self.install_house_proficiency_equipment(runtime, actor, session, fence, &equipment)
                .await?;
            let native = self.active_generation?.native_gameplay()?;
            let mantra = equipped_mantra(&equipment, native)?;
            let wheel_hands = equipped_wheel_hands(&equipment, native);
            let (proficiency_weapon, proficiency_defense, proficiency_shield_modifier) =
                self.equipped_proficiency_defense(session, &equipment)?;
            let mut states = self.states.spell_states.lock().await;
            let state = states.house_equipment_state_mut(runtime, actor, session, fence)?;
            let timed = self.prepare_live_imbuements(session, &equipment, imbuements);
            install_worn_conditions(state, &equipment, native)?;
            state.install_equipped_wear(self.prepare_equipped_wear(session, &equipment, native)?);
            state.install_wheel_equipment(wheel_hands);
            state.install_wheel_proficiency(
                proficiency_weapon.as_deref(),
                proficiency_defense,
                proficiency_shield_modifier,
            );
            state.install_timed_equipment(timed.map(|(projection, _)| projection));
            install_prepared_effects(state, effects, armor, defence, mana_shield, offence, mantra);
        }
        Some(())
    }
}

/// Publish conditions from the committed worn forms after a move or an expiry.
pub(in crate::gameplay_transport) fn install_worn_conditions(
    state: &mut crate::spell::cast::PlayerSpellState,
    equipment: &EquipmentSnapshot,
    native: &NativeGameplayState,
) -> Option<()> {
    let regeneration = equipped_regeneration(equipment, native)?;
    let invisible = equipped_invisibility(equipment, native)?;
    state.install_equipped_regeneration(regeneration);
    state.install_equipped_invisibility(invisible);
    Some(())
}

/// One native equipment projection shared by both admitted scopes.
fn install_prepared_effects(
    state: &mut crate::spell::cast::PlayerSpellState,
    effects: EquipmentEffects,
    armor: u32,
    defence: Option<HandDefence>,
    mana_shield: bool,
    offence: EquippedOffence,
    mantra: u32,
) {
    state.install_equipped_mantra(mantra);
    state.install_equipped_imbuement_bonuses(effects.imbuement_skills, effects.imbuement_speed);
    state.install_equipped_physical_protection(physical_protection(&effects));
    use crate::content::ReferenceResistanceKind as Kind;
    for kind in [
        Kind::Ice,
        Kind::Energy,
        Kind::Fire,
        Kind::Holy,
        Kind::Earth,
        Kind::Death,
        Kind::ManaDrain,
        Kind::LifeDrain,
        Kind::Drown,
    ] {
        state.install_equipped_element_protection(kind, effects.protections.get(&kind).copied());
    }
    install_suppressions(state, effects);
    state.install_equipped_armor(armor);
    state.install_equipped_defence(defence);
    state.install_equipped_mana_shield(mana_shield);
    state.install_equipped_offence(offence);
}

/// EQUIP-PROTECTION-1: the summed physical protection of `effects`, installed on admission and
/// committed moves; field-only protections never meet a physical hit.
pub(in crate::gameplay_transport) fn physical_protection(
    effects: &EquipmentEffects,
) -> Option<crate::content::ReferenceRationalPercent> {
    effects
        .protections
        .get(&crate::content::ReferenceResistanceKind::Physical)
        .copied()
}

/// EQUIP-0 §4: share the same suppression mapping on admission and committed moves.
pub(in crate::gameplay_transport) fn install_suppressions(
    state: &mut crate::spell::cast::PlayerSpellState,
    effects: EquipmentEffects,
) {
    use oteryn_gameplay_content::content::item_abilities::AbilitySuppression;
    use oteryn_gameplay_domain::domain::condition::{ConditionType, DotElement, StatusKind};
    state.conditions.set_suppressed(
        effects
            .suppressions
            .into_iter()
            .map(|kind| match kind {
                AbilitySuppression::Drown => ConditionType::DamageOverTime(DotElement::Drown),
                AbilitySuppression::Drunk => ConditionType::Status(StatusKind::Drunk),
            })
            .collect(),
    );
}

#[cfg(test)]
#[path = "equipment_effects_owner_tests.rs"]
pub(in crate::gameplay_transport) mod tests;

#[path = "equipment_combat_charges.rs"]
pub(in crate::gameplay_transport) mod combat_charges;

#[path = "equipment_field.rs"]
mod field;
