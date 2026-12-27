//! INSPECT-1 read-only composition. Handles, current custody and the content pin are
//! revalidated after metadata I/O; instance identities never leave the server.

pub mod catalogue;
pub mod imbuement_text;
pub mod sources;

use crate::content::ReferenceItemField::Known;
use crate::content::native_gameplay::ItemProfileRecord;
use crate::durability::inspection::ItemMetadata;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::gameplay_transport::item_look::ItemObservationError;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_items::imbuement::imbuement_scroll;
use oteryn_gameplay_items::item_ref_admission::definition_ref;
use oteryn_protocol_oteryn::inspection::{InspectedItem, Reply, Request};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TRADE_BEFORE_METADATA:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub async fn inspect_with_retry<'r>(
    request: Request,
    budget: impl FnOnce() -> oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget<'r>,
    mut attempt: impl AsyncFnMut(&mut InspectionRetry) -> Option<Reply>,
) -> Option<Reply> {
    if matches!(
        request,
        Request::Item(_) | Request::Player(_) | Request::Trade { .. }
    ) {
        let budget = budget();
        oteryn_gameplay_dispatch_core::gameplay_transport::within_operation(
            budget.deadline,
            Box::pin(retry_inspection(&budget, attempt)),
        )
        .await
        .inspect_err(|_| {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "event=inspection_unavailable cause=deadline",
            );
        })
        .ok()
        .flatten()
    } else {
        attempt(&mut InspectionRetry::None).await
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum InspectionRetry {
    None,
    Holder,
    Changed,
    LaneBusy,
}

pub async fn retry_inspection<T>(
    budget: &oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget<'_>,
    mut attempt: impl AsyncFnMut(&mut InspectionRetry) -> Option<T>,
) -> Option<T> {
    loop {
        let mut retry = InspectionRetry::None;
        let reply = attempt(&mut retry).await;
        let repeat = match retry {
            InspectionRetry::None => {
                if reply.is_none() {
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event("event=inspection_unavailable cause=not_observed");
                }
                return reply;
            }
            InspectionRetry::Holder => budget
                .retries_unavailable(oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
                .await,
            InspectionRetry::Changed => budget.retries_changed_snapshot().await,
            InspectionRetry::LaneBusy => budget.retries_observation().await,
        };
        if !repeat {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "event=inspection_unavailable cause={retry:?}"
            ));
            return None;
        }
    }
}

pub fn item_observation<T>(
    result: Result<T, ItemObservationError>,
    retry: &mut InspectionRetry,
) -> Option<T> {
    if matches!(result, Err(ItemObservationError::HolderBusy)) {
        *retry = InspectionRetry::Holder;
    }
    result.ok()
}

#[cfg(any(test, feature = "test-support"))]
pub type InspectionPause = (
    std::sync::Arc<tokio::sync::Notify>,
    std::sync::Arc<tokio::sync::Notify>,
);

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PAUSE_ITEM_LOOKUP: std::cell::Cell<Option<(bool, InspectionPause)>>;
    pub static PAUSE_PUBLICATION: std::cell::Cell<Option<InspectionPause>>;
}

#[cfg(any(test, feature = "test-support"))]
pub async fn pause_item_lookup(verification: bool) {
    let pause = PAUSE_ITEM_LOOKUP.try_with(|slot| match slot.take() {
        Some((after, pause)) if after == verification => Some(pause),
        other => {
            slot.set(other);
            None
        }
    });
    if let Ok(Some((entered, resume))) = pause {
        entered.notify_one();
        resume.notified().await;
    }
}

pub fn current_inspector(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    runtime: &ChannelRuntimeV1,
    admitted: AdmittedSession,
    actor: ExactActorRef,
) -> bool {
    runtime.owner_fence().is_ok()
        && pinned_index(runtime, owner.active_generation).is_some()
        && runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && admitted.item_fence.is_none_or(|fence| {
            let binding = runtime.binding();
            fence.game_session_id == admitted.game_session_id
                && fence.runtime_scope == binding.runtime_scope()
                && fence.scope_ownership_generation == binding.scope_generation()
                && runtime
                    .bound_attacker_lease(actor, admitted.game_session_id)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
        })
}

pub async fn player(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: crate::foundation::ExactActorRef,
    target: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> Option<(
    crate::foundation::ExactActorRef,
    crate::foundation::GameSessionId,
)> {
    let mut runtime = owner
        .root
        .without_holder_reservation(owner.runtime.lock())
        .await;
    player_for(owner, &mut runtime, actor, target)
}

pub fn player_for(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    target: EntityRef,
) -> Option<(ExactActorRef, GameSessionId)> {
    match oteryn_gameplay_dispatch_core::gameplay_transport::item_look::runtime_look_creature(
        runtime,
        owner.states.chat.npc_talk(),
        actor,
        target,
    )
    .ok()?
    {
        oteryn_gameplay_dispatch_core::gameplay_transport::item_look::RuntimeLook::Player {
            actor,
            session,
            ..
        } => Some((actor, session)),
        _ => None,
    }
}

pub async fn metadata(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    admitted: AdmittedSession,
    key: ItemKey,
    definition: &TypedDefinitionRef,
    count: u32,
    retry: &mut InspectionRetry,
) -> Option<Option<ItemMetadata>> {
    let ItemKey::Instance(instance) = key else {
        return Some(None);
    };
    let metadata = item_observation(
        owner
            .root
            .read_inspection_metadata(owner.character, admitted.world_id, instance)
            .await
            .map_err(ItemObservationError::carried_read),
        retry,
    )??;
    if &metadata.definition != definition || metadata.quantity != count {
        return None;
    }
    Some(Some(metadata))
}

pub async fn project(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    slot: u8,
    definition: &TypedDefinitionRef,
    count: u32,
    metadata: Option<&ItemMetadata>,
) -> Option<InspectedItem> {
    let runtime = owner
        .root
        .without_holder_reservation(owner.runtime.lock())
        .await;
    runtime.owner_fence().ok()?;
    let reference = definition_ref(pinned_index(&runtime, owner.active_generation)?, definition)?;
    let policy = owner
        .active_generation?
        .native_gameplay()?
        .item_policy(&definition.production_key, &definition.revision_ref)?;
    if policy.source_digest() != runtime.content_pin().server_artifact_digest()
        || policy.record().production_definition.family != definition.family
    {
        return None;
    }
    let weight = if let Some(metadata) = metadata {
        let mut total = 0u64;
        for (definition, count) in &metadata.contents {
            let policy = owner
                .active_generation?
                .native_gameplay()?
                .item_policy(&definition.production_key, &definition.revision_ref)?;
            let Known(physical) = &policy.record().semantics.physical else {
                return None;
            };
            let Known(weight) = physical.weight else {
                return None;
            };
            total = total.checked_add(u64::from(weight).checked_mul(u64::from(*count))?)?;
        }
        Some(total)
    } else {
        None
    };
    details(
        policy.record(),
        slot,
        reference.get(),
        count,
        metadata,
        weight,
    )
}

pub fn details(
    record: &ItemProfileRecord,
    slot: u8,
    reference: u32,
    count: u32,
    metadata: Option<&ItemMetadata>,
    total_weight: Option<u64>,
) -> Option<InspectedItem> {
    let s = &record.semantics;
    let Known(presentation) = &s.presentation else {
        return None;
    };
    let Known(name) = &presentation.name else {
        return None;
    };
    let two_handed = matches!(&s.equipment,Known(equipment) if matches!(&equipment.patterns,Known(patterns) if !patterns.is_empty() && patterns.iter().all(|pattern| pattern.primary_slot==Known(crate::content::ReferenceEquipmentSlot::Weapon) && matches!(&pattern.additional_reserved_slots,Known(slots) if slots.contains(&crate::content::ReferenceEquipmentSlot::Shield)))));
    let mut attributes = Vec::new();
    let mut add = |label: &str, value: String| {
        if !value.is_empty() {
            attributes.push((label.to_owned(), value));
        }
    };
    if let Some(category) =
        crate::gameplay_transport::inspection::catalogue::page_catalogue::category(record)
    {
        add("category", category);
    }
    if let Known(value) = &presentation.description {
        add("Description", value.clone());
    }
    if let Known(value) = &s.container
        && let Known(capacity) = value.capacity
    {
        add("Capacity", capacity.to_string());
    }
    if let Known(weapon) = &s.weapon {
        let elemental = match &weapon.elemental {
            Known(elements) => elements
                .iter()
                .filter_map(|e| match e.points {
                    Known(points) if points.0 != 0 => Some(format!(
                        "{} {}",
                        points.0,
                        format!("{:?}", e.element).to_lowercase()
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" + "),
            _ => String::new(),
        };
        let attack = match weapon.attack {
            Known(v) => v.0,
            _ => 0,
        };
        let ranged = matches!(
            weapon.weapon_type,
            Known(
                crate::content::ReferenceWeaponType::Distance
                    | crate::content::ReferenceWeaponType::Ammunition
            )
        );
        if ranged {
            let mut parts = Vec::new();
            if attack != 0 {
                parts.push(format!("attack +{attack}"));
            }
            if let Known(hit) = weapon.hit_chance
                && hit.numerator != 0
            {
                parts.push(format!(
                    "chance to hit +{}%",
                    ratio(hit.numerator, hit.denominator)
                ));
            }
            if let Known(range) = weapon.range
                && range.0 != 0
            {
                parts.push(format!("{} fields", range.0));
            }
            add("Attack", parts.join(", "));
        } else if attack != 0 || !elemental.is_empty() {
            add(
                "Attack",
                if elemental.is_empty() {
                    attack.to_string()
                } else if attack == 0 {
                    elemental
                } else {
                    format!("{attack} physical + {elemental}")
                },
            );
        }
        if let Known(kind) = weapon.weapon_type {
            add(
                "Weapon Type",
                format!(
                    "{}{}",
                    match kind {
                        crate::content::ReferenceWeaponType::Ammunition => "ammunition",
                        crate::content::ReferenceWeaponType::Axe => "axe",
                        crate::content::ReferenceWeaponType::Club => "club",
                        crate::content::ReferenceWeaponType::Distance => "distance",
                        crate::content::ReferenceWeaponType::Fist => "fist",
                        crate::content::ReferenceWeaponType::Shield => "shield",
                        crate::content::ReferenceWeaponType::Spellbook => "shield",
                        crate::content::ReferenceWeaponType::Sword => "sword",
                        crate::content::ReferenceWeaponType::Wand => "wand",
                    },
                    if two_handed { ", two-handed" } else { "" }
                ),
            );
        }
        if let Known(defense) = weapon.defense {
            let extra = match weapon.extra_defense {
                Known(v) => v.0,
                _ => 0,
            };
            if defense.0 != 0 || extra != 0 {
                add(
                    "Defence",
                    if extra == 0 {
                        defense.0.to_string()
                    } else {
                        format!("{} {extra:+}", defense.0)
                    },
                );
            }
        }
        if let Known(hit) = weapon.hit_chance
            && hit.numerator != 0
        {
            add("HitChance", ratio(hit.numerator, hit.denominator));
        }
    }
    if let Known(protection) = &s.protection {
        if let Known(armor) = protection.armor
            && armor.0 != 0
        {
            add("Armor", armor.0.to_string());
        }
        if let Known(resistances) = &protection.resistances {
            let values: Vec<_> = resistances
                .iter()
                .filter_map(|r| {
                    if r.kind == crate::content::ReferenceResistanceKind::FireField {
                        return None;
                    }
                    let Known(p) = r.percent else {
                        return None;
                    };
                    (p.numerator != 0).then(|| {
                        format!(
                            "{} {}%",
                            format!("{:?}", r.kind).to_lowercase(),
                            signed_ratio(p.numerator, p.denominator)
                        )
                    })
                })
                .collect();
            if !values.is_empty() {
                add("Protection", values.join(", "));
            }
            for resistance in resistances {
                if resistance.kind == crate::content::ReferenceResistanceKind::FireField
                    && let Known(p) = resistance.percent
                    && p.numerator != 0
                {
                    add(
                        "Field Protection",
                        format!("fire {}%", signed_ratio(p.numerator, p.denominator)),
                    );
                }
            }
        }
    }
    if let Known(modifiers) = &s.skill_modifiers
        && let Known(modifiers) = &modifiers.modifiers
    {
        use crate::content::ReferenceModifierParameter as Parameter;
        use crate::content::ReferenceSkillModifierKind as Kind;
        let mut boosts = Vec::new();
        for modifier in modifiers {
            let Known(parameter) = &modifier.parameter else {
                continue;
            };
            if modifier.kind == Kind::Mantra {
                if let Parameter::SignedPoints(points) = parameter {
                    add("Mantra", points.0.to_string());
                }
                continue;
            }
            let value = match parameter {
                Parameter::SignedPoints(p) => format!("{:+}", p.0),
                Parameter::RationalPercent(p) => {
                    format!("{}%", signed_ratio(p.numerator, p.denominator))
                }
                Parameter::Cells(v) => v.0.to_string(),
                Parameter::Milliseconds(v) => v.0.to_string(),
                Parameter::Boolean(_) => String::new(),
                Parameter::Element(e) => format!("{e:?}"),
            };
            let label = match modifier.kind {
                Kind::MagicLevelPoints => "Magic Level",
                Kind::DeathMagicLevelPoints => "Death Magic Level",
                Kind::EarthMagicLevelPoints => "Earth Magic Level",
                Kind::EnergyMagicLevelPoints => "Energy Magic Level",
                Kind::FireMagicLevelPoints => "Fire Magic Level",
                Kind::HolyMagicLevelPoints => "Holy Magic Level",
                Kind::IceMagicLevelPoints => "Ice Magic Level",
                Kind::HealingMagicLevelPoints => "Healing Magic Level",
                Kind::Speed => "Speed",
                Kind::CleavePercent => "Cleave",
                Kind::ReflectDamage => "Damage Reflection",
                Kind::PerfectShotDamage | Kind::PerfectShotRange => continue,
                Kind::ElementalBond => "Elemental Bond",
                Kind::Invisibility if matches!(parameter, Parameter::Boolean(true)) => {
                    "Invisibility"
                }
                Kind::ManaShield if matches!(parameter, Parameter::Boolean(true)) => "Mana Shield",
                Kind::SuppressDrunk if matches!(parameter, Parameter::Boolean(true)) => {
                    "Hard Drinking"
                }
                Kind::SkillAxe
                | Kind::SkillClub
                | Kind::SkillDistance
                | Kind::SkillFist
                | Kind::SkillShield
                | Kind::SkillSword
                | Kind::CriticalHitChance
                | Kind::CriticalHitDamage
                | Kind::LifeLeechAmount
                | Kind::ManaLeechAmount => {
                    let name = match modifier.kind {
                        Kind::SkillAxe => "axe fighting",
                        Kind::SkillClub => "club fighting",
                        Kind::SkillDistance => "distance fighting",
                        Kind::SkillFist => "fist fighting",
                        Kind::SkillShield => "shielding",
                        Kind::SkillSword => "sword fighting",
                        Kind::CriticalHitChance => "critical hit chance",
                        Kind::CriticalHitDamage => "critical extra damage",
                        Kind::LifeLeechAmount => "life leech",
                        Kind::ManaLeechAmount => "mana leech",
                        _ => return None,
                    };
                    boosts.push(format!("{name} {value}"));
                    continue;
                }
                _ => continue,
            };
            if modifier.kind == Kind::MagicLevelPoints {
                boosts.push(format!("magic level {value}"));
            }
            if modifier.kind == Kind::Speed
                && let Parameter::SignedPoints(points) = parameter
            {
                boosts.push(format!("speed {:+}", points.0 >> 1));
            }
            if value.is_empty() {
                add("Effect", label.to_owned());
            } else {
                add(label, value);
            }
        }
        let parameter = |kind| {
            modifiers
                .iter()
                .find(|m| m.kind == kind)
                .and_then(|m| match &m.parameter {
                    Known(p) => Some(p),
                    _ => None,
                })
        };
        if let (Some(Parameter::SignedPoints(damage)), Some(Parameter::Cells(range))) = (
            parameter(Kind::PerfectShotDamage),
            parameter(Kind::PerfectShotRange),
        ) && range.0 != 0
        {
            add(
                "Perfect Shot",
                format!("{:+} at range {}", damage.0, range.0),
            );
        }
        let flat = match parameter(Kind::MagicShieldCapacityFlat) {
            Some(Parameter::SignedPoints(p)) => Some(p.0),
            _ => None,
        };
        let percent = match parameter(Kind::MagicShieldCapacityPercent) {
            Some(Parameter::RationalPercent(p)) => Some(*p),
            _ => None,
        };
        if flat.is_some_and(|p| p != 0) || percent.is_some_and(|p| p.numerator != 0) {
            add(
                "Magic Shield Capacity",
                format!(
                    "{:+} and {}%",
                    flat.unwrap_or(0),
                    percent.map_or_else(|| "0".into(), |p| ratio(p.numerator, p.denominator))
                ),
            );
        }
        let regenerates = |(gain, ticks)| matches!((parameter(gain),parameter(ticks)),(Some(Parameter::SignedPoints(gain)),Some(Parameter::Milliseconds(ticks))) if gain.0>0 && ticks.0>0);
        if regenerates((Kind::HealthGain, Kind::HealthTicks))
            || regenerates((Kind::ManaGain, Kind::ManaTicks))
        {
            add("Effect", "Faster Regeneration".into());
            boosts.push("faster regeneration".into());
        }
        if !boosts.is_empty() {
            add("Skill Boost", boosts.join(", "));
        }
    }
    if let Some(forge) = &record.authoring.forge {
        add("Classification", forge.classification.to_string());
        if let Some(metadata) = metadata {
            add("Tier", tier_description(record, metadata.tier));
        }
    }
    if let Known(imbuement) = &s.imbuement
        && let Known(slots) = imbuement.slot_count
    {
        if let Some(metadata) = metadata {
            for slot in 0..slots {
                let value = if let Some(i) = metadata
                    .imbuements
                    .iter()
                    .find(|i| i.slot == slot && i.remaining_ms != 0)
                {
                    let tier = match i.tier {
                        1 => "Basic",
                        2 => "Intricate",
                        3 => "Powerful",
                        _ => return None,
                    };
                    let minutes = i.remaining_ms / 60_000;
                    let (name, description) = imbuement_description(i.category + 1, i.tier)?;
                    format!(
                        "{tier} {name} ({description}), lasts {:02}:{:02}h while fighting.",
                        minutes / 60,
                        minutes % 60
                    )
                } else {
                    "empty".to_owned()
                };
                add(&format!("Imbuement Slot {}", slot + 1), value);
            }
        } else if slots != 0 {
            add("Imbuement Slots", slots.to_string());
        }
    }
    if let Some(scroll) = record
        .production_definition
        .production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
        .and_then(imbuement_scroll)
        && let Some((_, description)) = imbuement_description(scroll.family, scroll.tier)
    {
        add("Imbuement Effect", description.to_owned());
    }
    if let Known(physical) = &s.physical
        && let Known(weight) = physical.weight
    {
        let total = total_weight.unwrap_or(u64::from(weight).checked_mul(u64::from(count))?);
        add(
            if metadata.is_some() && matches!(s.container, Known(_)) {
                "Total Weight"
            } else {
                "Weight"
            },
            format!("{}.{:02} oz", total / 100, total % 100),
        );
    }
    if let Some(metadata) = metadata {
        let charges = metadata.charges.or(match &s.charges {
            Known(charges) => match charges.count {
                Known(count) => Some(count),
                _ => None,
            },
            _ => None,
        });
        if let Some(charges) = charges {
            add("Charges", format!("{charges}/{charges}"));
        }
        if let Some(remaining) = metadata.remaining_ms {
            add("Expires", format!("{} seconds", remaining / 1000));
        }
    } else {
        if let Known(charges) = &s.charges
            && let Known(count) = charges.count
            && count != 0
        {
            add("Charges", format!("{count}/{count}"));
        }
        if let Known(temporal) = &s.temporal
            && let Known(duration) = temporal.duration
        {
            add(
                "Total Expire Time",
                format!("{} seconds", duration.0 / 1000),
            );
        }
    }
    if let Known(trade) = &s.trade_restrictions {
        let tradeable = if metadata.is_some() {
            &trade.tradeable
        } else {
            &trade.marketable
        };
        if tradeable == &Known(true)
            && !metadata.is_some_and(|m| m.imbuements.iter().any(|i| i.remaining_ms != 0))
        {
            add(
                if metadata.is_some() {
                    "Tradeable"
                } else {
                    "Tradeable In Market"
                },
                "yes".into(),
            );
        }
    }
    if let Some(level) = record.authoring.required_magic_level
        && level != 0
    {
        add("Required Magic Level", level.to_string());
    }
    if let Known(equipment) = &s.equipment
        && let Known(patterns) = &equipment.patterns
        && let Some(first) = patterns.first()
    {
        if patterns.iter().all(|p| p.vocations == first.vocations)
            && let Known(vocations) = &first.vocations
            && !vocations.is_empty()
        {
            add(
                "Professions",
                vocations
                    .iter()
                    .map(|v| format!("{v:?}").to_lowercase())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        if patterns
            .iter()
            .all(|p| p.primary_slot == first.primary_slot)
            && let Known(slot) = first.primary_slot
        {
            add(
                "Body Position",
                if two_handed {
                    "both hands"
                } else {
                    match slot {
                        crate::content::ReferenceEquipmentSlot::Head => "head",
                        crate::content::ReferenceEquipmentSlot::Torso => "body",
                        crate::content::ReferenceEquipmentSlot::Legs => "legs",
                        crate::content::ReferenceEquipmentSlot::Feet => "feet",
                        crate::content::ReferenceEquipmentSlot::Weapon => "weapon hand",
                        crate::content::ReferenceEquipmentSlot::Shield => "shield hand",
                        crate::content::ReferenceEquipmentSlot::Amulet => "neck",
                        crate::content::ReferenceEquipmentSlot::Ring => "finger",
                        crate::content::ReferenceEquipmentSlot::Container => "container",
                        crate::content::ReferenceEquipmentSlot::Extra => "extra slot",
                    }
                }
                .to_owned(),
            );
        }
        if patterns.iter().all(|p| p.level == first.level)
            && let Known(level) = first.level
            && level != 0
        {
            add("Required Level", level.to_string());
        }
    }
    if let Known(requirements) = &s.use_requirements {
        if record.authoring.required_magic_level.is_none()
            && let Known(level) = requirements.min_magic_level
            && level != 0
        {
            add("Required Magic Level", level.to_string());
        }
        let patterns = match &s.equipment {
            Known(e) => match &e.patterns {
                Known(p) => Some(p),
                _ => None,
            },
            _ => None,
        };
        let has_level = patterns.is_some_and(|p| {
            p.first().is_some_and(|first| {
                matches!(first.level, Known(_)) && p.iter().all(|p| p.level == first.level)
            })
        });
        if !has_level
            && let Known(level) = requirements.min_level
            && level != 0
        {
            add("Required Level", level.to_string());
        }
        let has_vocations = patterns.is_some_and(|p| {
            p.first().is_some_and(|first| {
                matches!(&first.vocations,Known(v) if !v.is_empty())
                    && p.iter().all(|p| p.vocations == first.vocations)
            })
        });
        if !has_vocations
            && let Known(vocations) = &requirements.vocations
            && !vocations.is_empty()
        {
            add(
                "Professions",
                vocations
                    .iter()
                    .map(|v| format!("{v:?}").to_lowercase())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
    }
    let augment_text: Vec<_> = record
        .authoring
        .augments
        .iter()
        .filter_map(|a| a.inspection.as_deref())
        .collect();
    if !augment_text.is_empty() {
        add("Augments", augment_text.join(", "));
    }
    Some(InspectedItem {
        slot,
        definition_ref: reference,
        count,
        tier: metadata.map_or(0, |m| m.tier),
        name: name.clone(),
        attributes,
    })
}

/// Canary 47dfd51 item.cpp/config.lua.dist defaults; owner decision 22:
/// not verified against Global. These are display values, never combat authority.
pub fn tier_description(record: &ItemProfileRecord, tier: u8) -> String {
    use crate::content::ReferenceEquipmentSlot as Slot;
    use crate::content::ReferenceItemField::Known;
    if tier == 0 {
        return "0".into();
    }
    let t = u64::from(tier);
    let effect = if matches!(&record.semantics.weapon,Known(w) if matches!(w.weapon_type,Known(_)))
    {
        Some((5 * t * t + 40 * t + 5, "Onslaught"))
    } else {
        let slot = match &record.semantics.equipment {
            Known(e) => match &e.patterns {
                Known(p) => p.first().and_then(|p| match p.primary_slot {
                    Known(s) => Some(s),
                    _ => None,
                }),
                _ => None,
            },
            _ => None,
        };
        match slot {
            Some(Slot::Head) => Some((
                oteryn_gameplay_combat_rules::resolution::equipped_offence::helmet_momentum_bps(
                    tier,
                ),
                "Momentum",
            )),
            Some(Slot::Torso) => Some((
                (307576 * t * t + 4406970 * t + 260000 + 50000) / 100000,
                "Ruse",
            )),
            Some(Slot::Legs) => Some(((127 * t * t + 1070 * t + 73 + 50) / 100, "Transcendence")),
            Some(Slot::Feet) => Some((40 * t * t + 170 * t + 40, "Amplification")),
            _ => None,
        }
    };
    match effect {
        Some((chance, name)) => format!("{tier} ({}.{:02}% {name})", chance / 100, chance % 100),
        None => tier.to_string(),
    }
}

pub fn imbuement_description(family: u8, tier: u8) -> Option<(&'static str, &'static str)> {
    let index = crate::gameplay_transport::inspection::imbuement_text::DESCRIPTIONS
        .binary_search_by_key(&(family, tier), |&(family, tier, _, _)| (family, tier))
        .ok()?;
    let (_, _, name, description) =
        crate::gameplay_transport::inspection::imbuement_text::DESCRIPTIONS[index];
    Some((name, description))
}

pub fn ratio(n: i64, d: u64) -> String {
    if d == 1 {
        n.to_string()
    } else {
        format!("{n}/{d}")
    }
}

pub fn signed_ratio(n: i64, d: u64) -> String {
    if n >= 0 {
        format!("+{}", ratio(n, d))
    } else {
        ratio(n, d)
    }
}

pub async fn own_entity(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
) -> Option<EntityRef> {
    let runtime = owner
        .root
        .without_holder_reservation(owner.runtime.lock())
        .await;
    own_entity_for(&runtime, actor)
}

pub fn own_entity_for(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Option<EntityRef> {
    let visible = runtime.visible_players_and_npcs();
    let player = visible.players.iter().find(|p| p.actor == actor)?;
    Some(EntityRef {
        identity: actor.placement_identity(),
        generation: player.generation,
    })
}

pub async fn permission(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    admitted: AdmittedSession,
    action: u8,
    target: Option<EntityRef>,
) -> Option<Reply> {
    let actor = admitted.runtime_actor?;
    let own = own_entity(owner, actor).await?;
    let permissions = &owner.states.inspection_permissions;
    let peers = oteryn_protocol_oteryn::inspection::MAX_PERMISSION_PEERS;
    if action == 6 {
        let pending =
            permissions.with(admitted.game_session_id, own, |p| Some(p.requests.clone()))?;
        let mut requests = Vec::new();
        for (session, (entity, _)) in pending {
            if player(owner, actor, entity)
                .await
                .is_some_and(|(_, current)| session == current)
            {
                requests.push(entity);
            }
        }
        requests.sort_by_key(|p| (p.identity, p.generation));
        let mut reply = Reply::refused(8);
        reply.requests = requests;
        return Some(reply);
    }
    if action == 4 || action == 5 {
        permissions.with(admitted.game_session_id, own, |p| {
            p.all = action == 4;
            Some(())
        })?;
        return Some(Reply::refused(8));
    }
    let target = target?;
    let (_, session) = player(owner, actor, target).await?;
    match action {
        1 => {
            permissions.with(session, target, |p| {
                if p.requests.len() >= peers && !p.requests.contains_key(&admitted.game_session_id)
                {
                    return None;
                }
                p.requests
                    .insert(admitted.game_session_id, (own, tokio::time::Instant::now()));
                Some(())
            })?;
            Some(Reply::refused(7))
        }
        2 => {
            permissions.with(admitted.game_session_id, own, |p| {
                if p.grants.len() >= peers && !p.grants.contains_key(&session) {
                    return None;
                }
                p.grants.insert(session, target);
                p.requests.remove(&session);
                Some(())
            })?;
            Some(Reply::refused(8))
        }
        3 => {
            permissions.with(admitted.game_session_id, own, |p| {
                p.grants.remove(&session);
                p.requests.remove(&session);
                Some(())
            })?;
            Some(Reply::refused(8))
        }
        _ => None,
    }
}
