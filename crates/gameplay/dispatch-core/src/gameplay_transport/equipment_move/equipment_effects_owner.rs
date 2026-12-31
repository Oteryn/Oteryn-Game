//! Core part of `gameplay_transport::equipment_move::equipment_effects_owner`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::imbuement_clock::FightSource;
use super::super::imbuement_clock::ImbuementClock;
use super::super::imbuement_clock::LiveImbuements;
use super::super::timed_item_clock::ClockCheckpointError;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::imbuement::EquippedImbuement;
use crate::gameplay_transport::timed_item_content;
use crate::spell::cast::TimedEquipment;
use crate::spell::cast::TimedEquipmentSource;
use crate::spell::cast::TimedEquipmentValues;
use oteryn_gameplay_combat_rules::attack::AttackConstants;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_combat_rules::resolution::player_defence::HandDefence;
use oteryn_gameplay_combat_rules::resolution::player_defence::hand_defence;
use oteryn_gameplay_content::content::item_abilities::{
    item_ability_profile, item_offence_modifiers,
};
use oteryn_gameplay_items::equipment_effects::{
    EquipmentEffectInput, EquipmentEffects, derive_equipment_effects,
};
use oteryn_gameplay_items::imbuement::{ImbuementBonus, imbuement_bonus};
use std::sync::Arc;
use std::sync::Mutex;
pub mod combat_charges;
pub mod field;

use crate::content::ReferenceEquipmentSlot;
use crate::content::ReferenceItemField;
use crate::gameplay_transport::imbuement_clock::ImbuementAvailability;
use oteryn_gameplay_domain::domain::death::EquipmentSlot;

/// Durable slot codes are neither wire discriminants nor death draw indexes.
pub fn canonical_slot(slot: u8) -> Option<(EquipmentSlot, ReferenceEquipmentSlot)> {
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

pub fn in_own_slot(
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

/// Speed from the qualified worn read. Resolve the imbuement cutoff when the
/// recipient uses the read, including after any intervening awaits.
pub struct WornEquipmentSpeed {
    base: i32,
    swiftness: Vec<(String, i32)>,
    availability: ImbuementAvailability,
}

impl WornEquipmentSpeed {
    pub fn new(
        base: i32,
        swiftness: Vec<(String, i32)>,
        availability: ImbuementAvailability,
    ) -> Self {
        Self {
            base,
            swiftness,
            availability,
        }
    }

    pub fn current(&self) -> i64 {
        i64::from(self.base)
            + self
                .swiftness
                .iter()
                .filter(|(occurrence, _)| !self.availability.is_suspended(occurrence))
                .map(|(_, points)| i64::from(*points))
                .sum::<i64>()
    }
}

pub fn equipment_effects_inner(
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
                // The worn form replaces the stored one, so an ability that both state counts once.
                let worn_only = |ability: &ItemAbility| {
                    matches!(
                        ability,
                        ItemAbility::Speed(_)
                            | ItemAbility::Suppress(_)
                            | ItemAbility::SkillBoost { .. }
                    )
                };
                input
                    .profile
                    .abilities
                    .retain(|ability| !worn_only(ability));
                input
                    .profile
                    .abilities
                    .extend(active.abilities.into_iter().filter(worn_only));
            }
            for installed in imbuements
                .iter()
                .filter(|b| b.item == item.item_instance_id && b.remaining_ms > 0)
            {
                use crate::content::ReferenceResistanceKind as Kind;
                use oteryn_gameplay_content::content::item_abilities::AbilitySkill;
                use oteryn_gameplay_content::content::item_abilities::ItemAbility;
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

/// PARITY-EQUIP-MODIFIERS-1 (`Player::getSkillLevel` over `abilities.skills`): the critical hit
/// and leech skills of the items in their own slot, summed per skill and clamped to the skill
/// range. The ammo slot contributes nothing. `None`
/// for the same unreadable equipment [`equipment_effects`] refuses.
pub fn equipped_offence(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<EquippedOffence> {
    equipped_offence_inner(equipment, content, &[])
}

pub fn equipped_offence_inner(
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
        item_ability_profile(semantics).ok()?;
        if slot == EquipmentSlot::Ammo || !in_own_slot(semantics, semantic_slot) {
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
                let allowed = crate::gameplay_transport::imbuement::allowance(&semantics.imbuement)
                    .is_some_and(|allowance| {
                        installed.slot < allowance.slot_count
                            && allowance.offers.iter().any(|offer| {
                                offer.family == installed.category + 1
                                    && offer.tier == installed.tier
                            })
                    });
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
        // A timed item counts while worn, with the values of its worn form (Crystal 201189f8
        // `Player::getSkillLevel` reads the transformed item).
        let worn = timed_item_content::equipped_definition(content, &item.definition)?;
        let offence = item_offence_modifiers(
            &content
                .item_policy(&worn.production_key, &worn.revision_ref)?
                .record()
                .semantics,
        );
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
pub fn speed_term(equipment: &EquipmentSnapshot, content: &NativeGameplayState) -> Option<i32> {
    i32::try_from(equipment_effects_inner(equipment, content, true, &[])?.speed).ok()
}

pub fn speed_term_with_imbuements(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
    imbuements: &[EquippedImbuement],
    availability: crate::gameplay_transport::imbuement_clock::ImbuementAvailability,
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
    Some(WornEquipmentSpeed::new(base, swiftness, availability))
}

/// Crystal201189f player.cpp:12772-12787 sums positive item Mantra on six body slots.
/// Ammo, hands and the container do not contribute to Ascetic's mantra total.
pub fn equipped_mantra(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<u32> {
    use crate::content::ReferenceModifierParameter;
    use crate::content::ReferenceSkillModifierKind;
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

/// EQUIP-0 §4: read under the caller's spell lane, before its runtime lock.
impl super::super::AdmissionOwners<'_, '_, '_> {
    pub fn observe_clock_refusal(&self, error: ClockCheckpointError) {
        use crate::durability::CheckoutOutcome;
        match ClockCheckpointError::classify::<()>(Err(error)) {
            CheckoutOutcome::Busy(busy) => super::super::flag_busy(busy),
            CheckoutOutcome::Failed(error) => error.report(),
            CheckoutOutcome::Acquired(()) => {}
        }
    }
}

pub struct ImbuementProjection {
    pub live: Arc<LiveImbuements>,
    pub equipment: EquipmentSnapshot,
    pub content: Arc<NativeGameplayState>,
    pub worn: Vec<EquippedImbuement>,
    pub origin: std::time::Instant,
    #[cfg(any(test, feature = "test-support"))]
    test_owner_time: Arc<std::sync::atomic::AtomicU64>,
    pub base: Arc<TimedEquipmentValues>,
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
    pub fn now(&self) -> u64 {
        super::super::monk_save::owner_time(
            self.origin,
            #[cfg(any(test, feature = "test-support"))]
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

pub fn equipment_effects(
    equipment: &EquipmentSnapshot,
    content: &NativeGameplayState,
) -> Option<EquipmentEffects> {
    equipment_effects_inner(equipment, content, false, &[])
}

/// ENERGY-RING-1: only a mana-shield marker on the active form of a worn ring counts.
/// Backpack custody, another slot and inactive forms never grant the contribution.
pub fn equipped_mana_shield(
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

/// ARMOR-MITIGATION-1 (`Player::getArmor`): the armor of the items worn in their own head,
/// necklace, torso, legs, feet, ring and ammo slots; the hands and the container never count.
/// An item whose armor is not known contributes nothing; a negative armor value contributes
/// nothing. `None` for the same unreadable equipment [`equipment_effects`] refuses.
pub fn equipped_armor(equipment: &EquipmentSnapshot, content: &NativeGameplayState) -> Option<u32> {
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
pub fn equipped_defence(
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

/// Equipment effects and the owner snapshot one admission installs.
pub type AdmissionEffects = (
    EquipmentEffects,
    u32,
    Option<HandDefence>,
    bool,
    EquippedOffence,
    EquipmentSnapshot,
    Vec<EquippedImbuement>,
);

/// EQUIP-0 §4: read under the caller's spell lane, before its runtime lock.
impl super::super::AdmissionOwners<'_, '_, '_> {
    pub fn project_equipment_effects(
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

    pub fn prepare_live_imbuements(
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
            #[cfg(any(test, feature = "test-support"))]
            test_owner_time: self.states.test_owner_time.clone(),
            cached: Mutex::new((Vec::new(), base.clone())),
            base,
        };
        Some((TimedEquipment(Arc::new(projection)), live))
    }

    /// `effects`, or those of the gear that an equip from memory has put on since their read. The
    /// caller holds the runtime, and such an equip shows its own effects under it.
    pub fn of_worn_now(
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
}
