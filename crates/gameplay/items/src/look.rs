//! ITEM-LOOK-1 item description owner. Target lookup and visibility belong to dispatch.

use oteryn_gameplay_content::content::{
    REFERENCE_ITEM_MAX_DESCRIPTION_BYTES, REFERENCE_ITEM_MAX_NAME_BYTES, ReferenceBaseVocation,
    ReferenceItemField, ReferenceItemSemantics,
};
use std::num::NonZeroU32;

/// The whole look at ground, a wall or other scenery that has no item facts beside its name.
pub fn scenery_text(id: u16) -> String {
    crate::look_names::look_at_scenery(id)
}

/// The displayed text and the sensitive segments disclosed by its renderer.
pub struct LookDescription<'a> {
    pub text: String,
    pub near_description: Option<&'a str>,
    pub reading: Option<&'a str>,
}

/// Only qualified active-generation content supplies these facts in production.
/// Canary 47dfd51, item.cpp:3322-3347: weight and the definition description are near-only;
/// weapon statistics, requirements and charges are not distance gated.
/// Missing article/plural and instance attributes are never inferred from the name.
pub fn item_text(
    semantics: &ReferenceItemSemantics,
    count: NonZeroU32,
    look_distance: i32,
) -> Option<String> {
    describe_item(semantics, count, look_distance).map(|description| description.text)
}

pub fn describe_item(
    semantics: &ReferenceItemSemantics,
    count: NonZeroU32,
    look_distance: i32,
) -> Option<LookDescription<'_>> {
    item_text_inner(semantics, count, look_distance, None, None, None)
}

/// As `describe_item`, with the name of the item `id` when the definition has none.
pub fn describe_item_of(
    semantics: &ReferenceItemSemantics,
    count: NonZeroU32,
    look_distance: i32,
    id: Option<u16>,
) -> Option<LookDescription<'_>> {
    item_text_inner(semantics, count, look_distance, id, None, None)
}

/// The facts of one live item instance, read by its owner. A fact that is `None` keeps the
/// definition's own line.
#[derive(Debug, Default)]
pub struct LiveItem {
    /// The door number of a key.
    pub key_number: Option<u16>,
    pub charges: Option<u32>,
    pub remaining_ms: Option<u64>,
    /// `(slot, name, remaining milliseconds)` of every applied imbuement.
    pub imbuements: Option<Vec<(u8, String, u32)>>,
    /// The forge classification and the tier with its effect.
    pub classification: Option<(u8, String)>,
    /// A container's weight together with its contents.
    pub weight: Option<u64>,
}

/// As `describe_item_of`, for an item instance whose live facts are known.
pub fn describe_live_item<'a>(
    semantics: &'a ReferenceItemSemantics,
    count: NonZeroU32,
    look_distance: i32,
    id: Option<u16>,
    live: &LiveItem,
) -> Option<LookDescription<'a>> {
    item_text_inner(semantics, count, look_distance, id, None, Some(live))
}

/// Crystal `Item::parseShowDuration`: the two largest units, a zero second unit left out.
fn remaining_time(remaining_ms: u64) -> String {
    let unit =
        |value: u64, name: &str| format!("{value} {name}{}", if value == 1 { "" } else { "s" });
    let seconds = remaining_ms / 1000;
    let (large, small) = match seconds {
        86_400.. => (
            unit(seconds / 86_400, "day"),
            (seconds % 86_400 / 3600, "hour"),
        ),
        3600.. => (
            unit(seconds / 3600, "hour"),
            (seconds % 3600 / 60, "minute"),
        ),
        60.. => (unit(seconds / 60, "minute"), (seconds % 60, "second")),
        _ => (unit(seconds, "second"), (0, "second")),
    };
    if small.0 == 0 {
        format!(" that will expire in {large}")
    } else {
        format!(
            " that will expire in {large} and {}",
            unit(small.0, small.1)
        )
    }
}

/// Base-placement Look only. Borrow and bound untrusted text before copying it.
/// Carried/handle examination continues to use `item_text` without instance text.
pub fn item_text_with_reading(
    semantics: &ReferenceItemSemantics,
    count: NonZeroU32,
    look_distance: i32,
    item_id: Option<u16>,
    instance_text: &str,
    max_text_bytes: usize,
) -> Option<String> {
    describe_item_with_reading(
        semantics,
        count,
        look_distance,
        item_id,
        instance_text,
        max_text_bytes,
    )
    .map(|description| description.text)
}

pub fn describe_item_with_reading<'a>(
    semantics: &'a ReferenceItemSemantics,
    count: NonZeroU32,
    look_distance: i32,
    item_id: Option<u16>,
    instance_text: &'a str,
    max_text_bytes: usize,
) -> Option<LookDescription<'a>> {
    let mut end = instance_text.len().min(max_text_bytes);
    while !instance_text.is_char_boundary(end) {
        end -= 1;
    }
    item_text_inner(
        semantics,
        count,
        look_distance,
        item_id,
        Some((item_id, &instance_text[..end])),
        None,
    )
}

fn item_text_inner<'a>(
    semantics: &'a ReferenceItemSemantics,
    count: NonZeroU32,
    look_distance: i32,
    id: Option<u16>,
    reading: Option<(Option<u16>, &'a str)>,
    live: Option<&LiveItem>,
) -> Option<LookDescription<'a>> {
    use ReferenceItemField::Known;
    let presentation = match &semantics.presentation {
        Known(presentation) => Some(presentation),
        _ => None,
    };
    let name = presentation.and_then(|presentation| match &presentation.name {
        Known(name) => Some(name),
        _ => None,
    });
    if name.is_some_and(|name| name.trim().is_empty() || name.len() > REFERENCE_ITEM_MAX_NAME_BYTES)
    {
        return None;
    }
    let description = presentation.and_then(|presentation| match &presentation.description {
        Known(description) => Some(description),
        _ => None,
    });
    if description.is_some_and(|text| text.len() > REFERENCE_ITEM_MAX_DESCRIPTION_BYTES) {
        return None;
    }
    let stack = matches!(&semantics.stack, Known(stack) if stack.stackable == Known(true))
        && count.get() > 1;
    // Presentation currently has no article or plural field. Preserve the admitted name.
    let mut text = match name {
        Some(name) if stack => format!("You see {count} {name}"),
        Some(name) => format!("You see {name}"),
        None => format!(
            "You see {}",
            crate::look_names::look_name(id?, if stack { count.get() } else { 1 })
        ),
    };
    let mut attributes = Vec::new();
    if let Known(weapon) = &semantics.weapon {
        if let Known(attack) = weapon.attack
            && attack.0 != 0
        {
            let mut attack_text = format!("Atk:{}", attack.0);
            if let Known(elements) = &weapon.elemental {
                for elemental in elements {
                    if let Known(points) = elemental.points
                        && points.0 != 0
                    {
                        if !attack_text.contains(" physical") {
                            attack_text.push_str(" physical");
                        }
                        attack_text.push_str(&format!(
                            " + {} {}",
                            points.0,
                            element_name(elemental.element)
                        ));
                    }
                }
            }
            attributes.push(attack_text);
        }
        if !matches!(weapon.attack, Known(attack) if attack.0 != 0)
            && let Known(elements) = &weapon.elemental
        {
            for elemental in elements {
                if let Known(points) = elemental.points
                    && points.0 != 0
                {
                    attributes.push(format!("{} {}", points.0, element_name(elemental.element)));
                }
            }
        }
        if let Known(range) = weapon.range
            && range.0 != 0
        {
            attributes.push(format!("Range:{}", range.0));
        }
        if let Known(chance) = weapon.hit_chance
            && chance.numerator != 0
        {
            attributes.push(format!("Hit% {}", signed_percent(chance)?));
        }
        if let Known(defense) = weapon.defense {
            let extra = match weapon.extra_defense {
                Known(extra) => extra.0,
                _ => 0,
            };
            if defense.0 != 0 || extra != 0 {
                attributes.push(if extra == 0 {
                    format!("Def:{}", defense.0)
                } else {
                    format!("Def:{} {extra:+}", defense.0)
                });
            }
        }
    }
    if let Known(protection) = &semantics.protection
        && let Known(armor) = protection.armor
        && armor.0 != 0
    {
        attributes.push(format!("Arm:{}", armor.0));
    }
    if let Known(protection) = &semantics.protection
        && let Known(resistances) = &protection.resistances
    {
        use oteryn_gameplay_content::content::ReferenceResistanceKind as Kind;
        for resistance in resistances {
            if let Known(percent) = resistance.percent
                && percent.numerator != 0
            {
                let name = match resistance.kind {
                    Kind::Death => "death",
                    Kind::Drown => "drown",
                    Kind::Earth | Kind::Poison => "earth",
                    Kind::Energy => "energy",
                    Kind::Fire => "fire",
                    Kind::Holy => "holy",
                    Kind::Ice => "ice",
                    Kind::LifeDrain => "life drain",
                    Kind::ManaDrain => "mana drain",
                    Kind::Physical => "physical",
                    Kind::FireField => "fire field",
                };
                attributes.push(format!("protection {name} {}%", signed_percent(percent)?));
            }
        }
    }
    if let Known(group) = &semantics.skill_modifiers
        && let Known(modifiers) = &group.modifiers
    {
        for modifier in modifiers {
            use oteryn_gameplay_content::content::{
                ReferenceModifierParameter as Parameter, ReferenceSkillModifierKind as Kind,
            };
            let name = match modifier.kind {
                Kind::SkillAxe => "axe fighting",
                Kind::SkillClub => "club fighting",
                Kind::SkillDistance => "distance fighting",
                Kind::SkillFist => "fist fighting",
                Kind::SkillShield => "shielding",
                Kind::SkillSword => "sword fighting",
                Kind::MagicLevelPoints => "magic level",
                Kind::Speed => "speed",
                Kind::DeathMagicLevelPoints => "death magic level",
                Kind::EarthMagicLevelPoints => "earth magic level",
                Kind::EnergyMagicLevelPoints => "energy magic level",
                Kind::FireMagicLevelPoints => "fire magic level",
                Kind::HolyMagicLevelPoints => "holy magic level",
                Kind::IceMagicLevelPoints => "ice magic level",
                Kind::HealingMagicLevelPoints => "healing magic level",
                Kind::CleavePercent => "cleave",
                Kind::CriticalHitChance => "critical hit chance",
                Kind::CriticalHitDamage => "critical extra damage",
                Kind::LifeLeechAmount => "life leech",
                Kind::LifeLeechChance => "life leech chance",
                Kind::ManaLeechAmount => "mana leech",
                Kind::ManaLeechChance => "mana leech chance",
                Kind::MagicShieldCapacityFlat | Kind::MagicShieldCapacityPercent => {
                    "magic shield capacity"
                }
                Kind::PerfectShotDamage => "perfect shot",
                Kind::PerfectShotRange => "perfect shot range",
                Kind::ReflectDamage | Kind::ReflectPercentAll => "damage reflection",
                Kind::HealthGain => "health gain",
                Kind::HealthTicks => "health interval",
                Kind::ManaGain => "mana gain",
                Kind::ManaTicks => "mana interval",
                Kind::ElementalBond => "elemental bond",
                Kind::Invisibility => "invisibility",
                Kind::ManaShield => "mana shield",
                Kind::Mantra => "mantra",
                Kind::SuppressDrown => "drowning protection",
                Kind::SuppressDrunk => "drunkenness protection",
            };
            match &modifier.parameter {
                Known(Parameter::SignedPoints(points)) if points.0 != 0 => {
                    attributes.push(format!("{name} {:+}", points.0))
                }
                Known(Parameter::RationalPercent(percent)) if percent.numerator != 0 => {
                    attributes.push(format!("{name} {}%", signed_percent(*percent)?))
                }
                Known(Parameter::Cells(cells)) if cells.0 != 0 => {
                    attributes.push(format!("{name} {}", cells.0))
                }
                Known(Parameter::Milliseconds(time)) if time.0 != 0 => {
                    attributes.push(format!("{name} {} ms", time.0))
                }
                Known(Parameter::Boolean(true)) => attributes.push(name.into()),
                Known(Parameter::Element(element)) => attributes.push(format!(
                    "{name} {}",
                    format!("{element:?}").to_ascii_lowercase()
                )),
                _ => continue,
            }
        }
    }
    if let Known(container) = &semantics.container
        && let Known(capacity) = container.capacity
        && capacity != 0
    {
        attributes.push(format!("Vol:{capacity}"));
    }
    if !attributes.is_empty() {
        text.push_str(&format!(" ({})", attributes.join(", ")));
    }
    if let Some(key) = live.and_then(|live| live.key_number) {
        text.push_str(&format!(" (Key:{key:04})"));
    }
    let full_duration = match &semantics.temporal {
        Known(temporal) => match temporal.duration {
            Known(duration) => Some(duration.0),
            _ => None,
        },
        _ => None,
    };
    // An unused item keeps the definition's line: content does not say which items the donor
    // would call full or brand-new (showCharges/showDuration).
    let full_charges = match &semantics.charges {
        Known(charges) => match charges.count {
            Known(count) => Some(count),
            _ => None,
        },
        _ => None,
    };
    let live_charges = live
        .and_then(|live| live.charges)
        .filter(|left| full_charges.is_none_or(|full| *left < full));
    if let Some(charges) = live_charges {
        let s = if charges == 1 { "" } else { "s" };
        text.push_str(&format!(" that has {charges} charge{s} left"));
    }
    let live_remaining = live
        .and_then(|live| live.remaining_ms)
        .filter(|left| full_duration.is_none_or(|full| *left < full));
    if let Some(remaining) = live_remaining {
        text.push_str(&remaining_time(remaining));
    }
    text.push('.');
    let distance_read =
        matches!(&semantics.readable_writeable, Known(facts) if facts.distance_read == Known(true));
    let raw_text = reading.filter(|(id, _)| distance_read && matches!(id, Some(7369..=7371)));
    let mut disclosed_reading = None;
    if let Some((_, instance)) = reading.filter(|_| distance_read && raw_text.is_none()) {
        text.push('\n');
        if look_distance <= 4 {
            if instance.is_empty() {
                text.push_str("Nothing is written on it.");
            } else {
                text.push_str("You read: ");
                text.push_str(instance);
                disclosed_reading = Some(instance);
            }
        } else {
            text.push_str("You are too far away to read it");
            if instance.is_empty() {
                text.push('.');
            }
        }
    }
    // Without live facts these are definition facts, not remaining instance charges/duration or
    // occupied slots. Content lacks Canary's showCharges/showDuration flags, so an unused charge
    // or an empty imbuement is not claimed.
    if live_charges.is_none()
        && let Some(count) = full_charges
    {
        text.push_str(&format!("\nMaximum charges: {count}."));
    }
    if live_remaining.is_none()
        && let Some(duration) = full_duration
    {
        text.push_str(&format!("\nFull duration: {} seconds.", duration / 1000));
    }
    if let Known(equipment) = &semantics.equipment
        && let Known(patterns) = &equipment.patterns
        && let Some(first) = patterns.first()
        && patterns
            .iter()
            .all(|pattern| pattern.level == first.level && pattern.vocations == first.vocations)
    {
        requirements(
            &mut text,
            &first.level,
            &ReferenceItemField::Unknown,
            &first.vocations,
            "wielded properly",
        );
    }
    if let Known(requirement) = &semantics.use_requirements {
        requirements(
            &mut text,
            &requirement.min_level,
            &requirement.min_magic_level,
            &requirement.vocations,
            "used",
        );
    }
    if let Known(imbuement) = &semantics.imbuement
        && let Known(slots) = imbuement.slot_count
        && slots != 0
    {
        if let Some(applied) = live.and_then(|live| live.imbuements.as_ref()) {
            let slots: Vec<_> = (0..slots)
                .map(|slot| {
                    // An imbuement that has run out leaves its slot empty.
                    match applied.iter().find(|row| row.0 == slot && row.2 != 0) {
                        Some((_, name, ms)) => {
                            let minutes = ms / 60_000;
                            format!("{name} {:02}:{:02}h", minutes / 60, minutes % 60)
                        }
                        None => "Empty Slot".into(),
                    }
                })
                .collect();
            text.push_str(&format!("\nImbuements: ({}).", slots.join(", ")));
        } else {
            text.push_str(&format!("\nImbuement slots: {slots}."));
        }
    }
    if let Some((classification, tier)) = live.and_then(|live| live.classification.as_ref()) {
        text.push_str(&format!("\nClassification: {classification} Tier: {tier}"));
    }
    let mut near_description = None;
    if look_distance <= 1 {
        if let Known(physical) = &semantics.physical
            && physical.pickupable == Known(true)
            && let Known(weight) = physical.weight
            && weight != 0
        {
            let weight = live
                .and_then(|live| live.weight)
                .unwrap_or(u64::from(weight) * if stack { u64::from(count.get()) } else { 1 });
            let subject = if stack { "They weigh" } else { "It weighs" };
            text.push_str(&format!(
                "\n{subject} {}.{:02} oz.",
                weight / 100,
                weight % 100
            ));
        }
        if let Some(description) = description
            && !description.is_empty()
        {
            text.push('\n');
            text.push_str(description);
            near_description = Some(description.as_str());
        }
    }
    if let Some((_, instance)) = raw_text.filter(|(_, instance)| !instance.is_empty()) {
        text.push('\n');
        text.push_str(instance);
        disclosed_reading = Some(instance);
    }
    Some(LookDescription {
        text,
        near_description,
        reading: disclosed_reading,
    })
}

fn element_name(element: oteryn_gameplay_content::content::ReferenceWeaponElement) -> &'static str {
    use oteryn_gameplay_content::content::ReferenceWeaponElement as Element;
    match element {
        Element::Death => "death",
        Element::Earth => "earth",
        Element::Energy => "energy",
        Element::Fire => "fire",
        Element::Ice => "ice",
    }
}

// Display only: gameplay arithmetic continues to use the exact canonical rational.
#[allow(clippy::cast_precision_loss)]
fn signed_percent(
    percent: oteryn_gameplay_content::content::ReferenceRationalPercent,
) -> Option<String> {
    percent.validate().ok()?;
    Some(format!(
        "{:+}",
        percent.numerator as f64 / percent.denominator as f64
    ))
}

fn requirements(
    text: &mut String,
    level: &ReferenceItemField<u16>,
    magic_level: &ReferenceItemField<u16>,
    vocations: &ReferenceItemField<Vec<ReferenceBaseVocation>>,
    action: &str,
) {
    use ReferenceItemField::Known;
    let mut details = Vec::new();
    if let Known(level) = level
        && *level != 0
    {
        details.push(format!("level {level} or higher"));
    }
    if let Known(level) = magic_level
        && *level != 0
    {
        details.push(format!("magic level {level} or higher"));
    }
    let names: Vec<_> = match vocations {
        Known(vocations) => vocations
            .iter()
            .map(|vocation| match vocation {
                ReferenceBaseVocation::Druid => "druids",
                ReferenceBaseVocation::Knight => "knights",
                ReferenceBaseVocation::Monk => "monks",
                ReferenceBaseVocation::Paladin => "paladins",
                ReferenceBaseVocation::Sorcerer => "sorcerers",
                ReferenceBaseVocation::None => "players with no vocation",
            })
            .collect(),
        _ => Vec::new(),
    };
    if names.is_empty() && details.is_empty() {
        return;
    }
    let names = if names.is_empty() {
        "players".into()
    } else {
        names.join(" and ")
    };
    text.push_str(&format!("\nIt can only be {action} by {names}"));
    if !details.is_empty() {
        text.push_str(" of ");
        text.push_str(&details.join(" and "));
    }
    text.push('.');
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use oteryn_gameplay_content::content::{ReferenceItemField as F, ReferenceItemPresentation};
    fn semantics(name: F<String>, description: F<String>) -> ReferenceItemSemantics {
        ReferenceItemSemantics {
            presentation: F::Known(ReferenceItemPresentation { name, description }),
            ..Default::default()
        }
    }

    #[test]
    fn look_renders_known_combat_attributes_at_any_distance() {
        use oteryn_gameplay_content::content::{
            ReferenceCells, ReferenceElementalAttack, ReferenceItemProtection,
            ReferenceItemSkillModifiers, ReferenceItemWeapon, ReferenceModifierBinding,
            ReferenceModifierParameter, ReferenceRationalPercent, ReferenceResistance,
            ReferenceResistanceKind, ReferenceSignedPoints, ReferenceSkillModifierKind,
            ReferenceWeaponElement,
        };
        let mut facts = semantics(F::Known("sword".into()), F::Unknown);
        facts.weapon = F::Known(ReferenceItemWeapon {
            weapon_type: F::Unknown,
            attack: F::Known(ReferenceSignedPoints(35)),
            defense: F::Unknown,
            extra_defense: F::Unknown,
            range: F::Known(ReferenceCells(7)),
            hit_chance: F::Known(ReferenceRationalPercent {
                numerator: 5,
                denominator: 1,
            }),
            max_hit_chance: F::Unknown,
            ammunition: F::Unknown,
            elemental: F::Known(vec![ReferenceElementalAttack {
                element: ReferenceWeaponElement::Fire,
                points: F::Known(ReferenceSignedPoints(10)),
            }]),
        });
        facts.protection = F::Known(ReferenceItemProtection {
            armor: F::Unknown,
            resistances: F::Known(vec![ReferenceResistance {
                kind: ReferenceResistanceKind::Ice,
                percent: F::Known(ReferenceRationalPercent {
                    numerator: -5,
                    denominator: 1,
                }),
            }]),
        });
        facts.skill_modifiers = F::Known(ReferenceItemSkillModifiers {
            modifiers: F::Known(vec![ReferenceModifierBinding {
                kind: ReferenceSkillModifierKind::SkillSword,
                target_domain: F::Unknown,
                evaluation_phase: F::Unknown,
                priority: F::Unknown,
                parameter: F::Known(ReferenceModifierParameter::SignedPoints(
                    ReferenceSignedPoints(3),
                )),
            }]),
        });
        for distance in [-1, 1, 9] {
            assert_eq!(
                item_text(&facts, NonZeroU32::MIN, distance).unwrap(),
                "You see sword (Atk:35 physical + 10 fire, Range:7, Hit% +5, protection ice -5%, sword fighting +3)."
            );
        }
    }

    #[test]
    fn formatter_uses_known_text_and_authoritative_count() {
        // ITEM-LOOK-1: count is only shown for known stacks; no separate Count line.
        let facts = semantics(
            F::Known("cheese".into()),
            F::Known("A cave-aged cheese.".into()),
        );
        assert_eq!(
            item_text(&facts, NonZeroU32::new(2).unwrap(), 1),
            Some("You see cheese.\nA cave-aged cheese.".into())
        );
        for unknown in [F::Unknown, F::Conflict, F::NotApplicable] {
            assert_eq!(
                item_text(
                    &semantics(F::Known("cheese".into()), unknown.clone()),
                    NonZeroU32::MIN,
                    1
                ),
                Some("You see cheese.".into())
            );
            assert_eq!(
                item_text(&semantics(unknown, F::Unknown), NonZeroU32::MIN, 1),
                None
            );
        }
        assert_eq!(
            item_text(&ReferenceItemSemantics::default(), NonZeroU32::MIN, 1),
            None
        );
    }

    #[test]
    fn formatter_preserves_existing_content_byte_limits() {
        use oteryn_gameplay_content::content::{
            REFERENCE_ITEM_MAX_DESCRIPTION_BYTES as DESCRIPTION,
            REFERENCE_ITEM_MAX_NAME_BYTES as NAME,
        };
        let valid = semantics(
            F::Known("é".repeat(NAME / 2)),
            F::Known("é".repeat(DESCRIPTION / 2)),
        );
        assert!(item_text(&valid, NonZeroU32::MAX, 1).is_some());
        let bad_name = semantics(F::Known("é".repeat(NAME / 2 + 1)), F::Unknown);
        let bad_description = semantics(
            F::Known("cheese".into()),
            F::Known("é".repeat(DESCRIPTION / 2 + 1)),
        );
        for invalid in [
            bad_name,
            bad_description,
            semantics(F::Known(" ".into()), F::Unknown),
        ] {
            assert_eq!(item_text(&invalid, NonZeroU32::MIN, 1), None);
        }
    }
    #[test]
    fn look_near_far_weight_and_stack_count_preserve_known_presentation() {
        use oteryn_gameplay_content::content::{ReferenceItemPhysical, ReferenceItemStack};
        // A plural supplied as the admitted name is kept; no guessed article or inflection.
        let mut facts = semantics(
            F::Known("berries".into()),
            F::Known("Fresh berries.".into()),
        );
        facts.stack = F::Known(ReferenceItemStack {
            stackable: F::Known(true),
            stack_max: F::Known(100),
        });
        facts.physical = F::Known(ReferenceItemPhysical {
            weight: F::Known(5),
            movable: F::Known(true),
            pickupable: F::Known(true),
        });
        let count = NonZeroU32::new(3).unwrap();
        assert_eq!(item_text(&facts, count, 9).unwrap(), "You see 3 berries.");
        for distance in [-1, 0, 1] {
            assert_eq!(
                item_text(&facts, count, distance).unwrap(),
                "You see 3 berries.\nThey weigh 0.15 oz.\nFresh berries."
            );
        }
        for weight in [1, 9, 10, 99, 100, 12345, u32::MAX] {
            if let F::Known(physical) = &mut facts.physical {
                physical.weight = F::Known(weight);
            }
            assert!(
                item_text(&facts, NonZeroU32::MIN, 1)
                    .unwrap()
                    .contains(&format!(
                        "It weighs {}.{:02} oz.",
                        weight / 100,
                        weight % 100
                    ))
            );
        }
        let max = u64::from(u32::MAX) * u64::from(u32::MAX);
        assert!(
            item_text(&facts, NonZeroU32::MAX, 1)
                .unwrap()
                .contains(&format!("They weigh {}.{:02} oz.", max / 100, max % 100))
        );
        for pickupable in [F::Known(false), F::Unknown, F::Conflict] {
            if let F::Known(physical) = &mut facts.physical {
                physical.pickupable = pickupable;
            }
            assert!(!item_text(&facts, count, 1).unwrap().contains(" oz."));
        }
    }

    #[test]
    fn look_charges_weapon_armor_and_requirements_are_visible_at_distance() {
        use oteryn_gameplay_content::content::{
            ReferenceItemCharges, ReferenceItemImbuement, ReferenceItemProtection,
            ReferenceItemTemporal, ReferenceItemUseRequirements, ReferenceItemWeapon,
            ReferenceMilliseconds, ReferenceSignedPoints, ReferenceUseEnforcementMode,
        };
        let mut facts = semantics(F::Known("sword".into()), F::Unknown);
        facts.weapon = F::Known(ReferenceItemWeapon {
            weapon_type: F::Unknown,
            attack: F::Known(ReferenceSignedPoints(35)),
            defense: F::Known(ReferenceSignedPoints(20)),
            extra_defense: F::Known(ReferenceSignedPoints(2)),
            range: F::Unknown,
            hit_chance: F::Unknown,
            max_hit_chance: F::Unknown,
            ammunition: F::Unknown,
            elemental: F::Unknown,
        });
        facts.protection = F::Known(ReferenceItemProtection {
            armor: F::Known(ReferenceSignedPoints(3)),
            resistances: F::Unknown,
        });
        facts.charges = F::Known(ReferenceItemCharges {
            count: F::Known(10),
        });
        facts.temporal = F::Known(ReferenceItemTemporal {
            consumption_mode: F::Unknown,
            duration: F::Known(ReferenceMilliseconds(120000)),
            stop_duration: F::Unknown,
            decay_target: F::Unknown,
        });
        facts.use_requirements = F::Known(ReferenceItemUseRequirements {
            min_level: F::Known(20),
            min_magic_level: F::Unknown,
            vocations: F::Known(vec![ReferenceBaseVocation::Knight]),
            enforcement_mode: ReferenceUseEnforcementMode::OnUse,
        });
        facts.imbuement = F::Known(ReferenceItemImbuement {
            slot_count: F::Known(2),
            allowed_family_tiers: F::Unknown,
            excluded_families: F::Unknown,
        });
        let expected = "You see sword (Atk:35, Def:20 +2, Arm:3).\nMaximum charges: 10.\nFull duration: 120 seconds.\nIt can only be used by knights of level 20 or higher.\nImbuement slots: 2.";
        for distance in [0, 1, 9, 16] {
            assert_eq!(
                item_text(&facts, NonZeroU32::MIN, distance).unwrap(),
                expected
            );
        }
        let live = |live: &LiveItem| {
            describe_live_item(&facts, NonZeroU32::MIN, 1, None, live)
                .unwrap()
                .text
        };
        assert_eq!(live(&LiveItem::default()), expected);
        assert_eq!(
            live(&LiveItem {
                charges: Some(10),
                remaining_ms: Some(120_000),
                ..Default::default()
            }),
            expected,
            "an unused item keeps the definition's lines"
        );
        assert_eq!(
            live(&LiveItem {
                key_number: None,
                charges: Some(1),
                remaining_ms: Some(61_999),
                imbuements: Some(vec![
                    (0, "Basic Strike".into(), 71_940_000),
                    (1, "Basic Void".into(), 0),
                ]),
                classification: Some((4, "1 (0.50% Onslaught)".into())),
                weight: None,
            }),
            "You see sword (Atk:35, Def:20 +2, Arm:3) that has 1 charge left that will expire in 1 minute and 1 second.\nIt can only be used by knights of level 20 or higher.\nImbuements: (Basic Strike 19:59h, Empty Slot).\nClassification: 4 Tier: 1 (0.50% Onslaught)"
        );
    }

    #[test]
    fn a_key_shows_its_number_in_four_digits() {
        let facts = semantics(F::Known("golden key".into()), F::Unknown);
        let live = LiveItem {
            key_number: Some(42),
            ..Default::default()
        };
        let look = describe_live_item(&facts, NonZeroU32::MIN, -1, None, &live).unwrap();
        assert_eq!(look.text, "You see golden key (Key:0042).");
    }

    #[test]
    fn a_live_container_weighs_its_contents_only_from_near() {
        let mut facts = semantics(F::Known("bag".into()), F::Unknown);
        facts.physical = F::Known(oteryn_gameplay_content::content::ReferenceItemPhysical {
            pickupable: F::Known(true),
            weight: F::Known(800),
            movable: F::Unknown,
        });
        let live = LiveItem {
            weight: Some(12_345),
            ..Default::default()
        };
        let text = |distance| {
            describe_live_item(&facts, NonZeroU32::MIN, distance, None, &live)
                .unwrap()
                .text
        };
        assert_eq!(text(-1), "You see bag.\nIt weighs 123.45 oz.");
        assert_eq!(text(2), "You see bag.");
    }

    #[test]
    fn remaining_time_shows_the_two_largest_units() {
        for (ms, expected) in [
            (90_000_000, " that will expire in 1 day and 1 hour"),
            (172_800_000, " that will expire in 2 days"),
            (7_260_000, " that will expire in 2 hours and 1 minute"),
            (120_000, " that will expire in 2 minutes"),
            (59_999, " that will expire in 59 seconds"),
        ] {
            assert_eq!(remaining_time(ms), expected);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod reading_tests {
    use super::*;
    use oteryn_gameplay_content::content::{
        ReferenceItemField as F, ReferenceItemPresentation, ReferenceItemReadableWriteable,
    };

    fn sign() -> ReferenceItemSemantics {
        ReferenceItemSemantics {
            presentation: F::Known(ReferenceItemPresentation {
                name: F::Known("sign".into()),
                description: F::Unknown,
            }),
            readable_writeable: F::Known(ReferenceItemReadableWriteable {
                readable: F::Unknown,
                writeable: F::Unknown,
                distance_read: F::Known(true),
                max_text_length: F::Unknown,
                write_once_target: F::Unknown,
            }),
            ..Default::default()
        }
    }
    fn read(facts: &ReferenceItemSemantics, distance: i32, text: &str) -> String {
        item_text_with_reading(facts, NonZeroU32::MIN, distance, Some(2012), text, 512).unwrap()
    }

    #[test]
    fn description_and_reading_disclosures_follow_their_own_distance_limits() {
        let mut facts = sign();
        if let F::Known(presentation) = &mut facts.presentation {
            presentation.description = F::Known("A brass plaque.".into());
        }
        for (distance, description, reading) in [
            (1, Some("A brass plaque."), Some("North")),
            (2, None, Some("North")),
            (4, None, Some("North")),
            (5, None, None),
        ] {
            let result = describe_item_with_reading(
                &facts,
                NonZeroU32::MIN,
                distance,
                Some(2012),
                "North",
                512,
            )
            .unwrap();
            assert_eq!(result.near_description, description);
            assert_eq!(result.reading, reading);
            assert_eq!(
                result.text.contains("A brass plaque."),
                description.is_some()
            );
            assert_eq!(result.text.contains("North"), reading.is_some());
        }
    }

    #[test]
    fn reading_near_zero_through_four_including_exactly_four() {
        for distance in 0..=4 {
            assert_eq!(
                read(&sign(), distance, "Go north!\nWelcome"),
                "You see sign.\nYou read: Go north!\nWelcome"
            );
        }
    }
    #[test]
    fn reading_five_and_other_floor_are_too_far() {
        for distance in [5, 15, 19] {
            assert_eq!(
                read(&sign(), distance, "North"),
                "You see sign.\nYou are too far away to read it"
            );
            assert_eq!(
                read(&sign(), distance, ""),
                "You see sign.\nYou are too far away to read it."
            );
        }
    }
    #[test]
    fn reading_empty_text_has_canary_period() {
        for distance in 0..=4 {
            assert_eq!(
                read(&sign(), distance, ""),
                "You see sign.\nNothing is written on it."
            );
        }
    }
    #[test]
    fn reading_non_distance_and_carried_items_keep_existing_description() {
        let mut facts = sign();
        // The handle path has no placement text, even at carried distance -1.
        assert_eq!(
            item_text(&facts, NonZeroU32::MIN, -1).unwrap(),
            "You see sign."
        );
        for gate in [F::Known(false), F::Unknown, F::Conflict, F::NotApplicable] {
            if let F::Known(group) = &mut facts.readable_writeable {
                group.distance_read = gate;
            }
            assert_eq!(read(&facts, 0, "private text"), "You see sign.");
        }
    }
    #[test]
    fn reading_goblet_exception_is_raw_and_not_distance_gated() {
        for id in 7369..=7371 {
            for distance in [0, 4, 5, 19] {
                assert_eq!(
                    item_text_with_reading(
                        &sign(),
                        NonZeroU32::MIN,
                        distance,
                        Some(id),
                        "Winner!",
                        512
                    )
                    .unwrap(),
                    "You see sign.\nWinner!"
                );
                assert_eq!(
                    item_text_with_reading(&sign(), NonZeroU32::MIN, distance, Some(id), "", 512)
                        .unwrap(),
                    "You see sign."
                );
            }
        }
    }
    #[test]
    fn reading_instance_is_bounded_before_copying_on_utf8_boundary() {
        let oversized = "界".repeat(10000);
        let output = read(&sign(), 0, &oversized);
        assert_eq!(
            output,
            format!("You see sign.\nYou read: {}", "界".repeat(170))
        );
        assert!(output.is_char_boundary(output.len()));
    }
}
