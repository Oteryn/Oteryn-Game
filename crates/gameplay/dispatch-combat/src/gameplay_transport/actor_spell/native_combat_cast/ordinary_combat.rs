//! Ordinary authored abilities use the same retained, fenced source transaction
//! as native combat. Actor identities, map flags and target predecessors come
//! from the actual owners; the client supplies only a spatial proposal.

pub mod preparation;

pub use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::applicable;
pub use preparation::planned_reads;

use crate::ability::AbilityOccurrence;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::{ChannelRuntimeV1, CharacterId, CommandRef, ExactActorRef, MovementFacing, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::native_combat_cast::{cast_direction, cast_position, cell, delta, direction, nonce, offset, plan_position, reject, source_cast_intent, source_parameter_intent};
use crate::spell::{Execution, OperationalCastFacts, ResolvedEffect, SpellDefinition};
use crate::spell::cast::{PaidOrdinaryCast, PlayerSpellState};
use crate::spell::chain::TilePosition;
use crate::spell::combat_batch::{Error, LiveActorBinding, OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, TimedCombatEffect, lower_native};
use crate::spell::executable_catalog::{AbilityProfile, DefinitionRef};
use crate::spell::magnitude_owner::PreparedMagnitudeOwner;
use crate::spell::native_combat::{CombatPlan, Direction, Element, MagnitudePlan, NativeCombatPlan};
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::spell::spell_presentations::{CueTarget, LocatedCueRequest, QualifiedCueTile, monk_bond_impact, uses_elemental_bond};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::OrdinaryItemCreation;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::tile;
use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::SpellTargetEquipment;
use oteryn_gameplay_spell_rules::dispatch_plans::{geometry as plans, ordinary_combat as rules};
use oteryn_gameplay_spell_rules::dispatch_plans::rune_use::{player_support_rune, selects_player_for_damage};
use oteryn_gameplay_spell_rules::ordinary_combat::World;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;
use serde_json::{Value, json};
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};

pub fn caster_front(
    caster: TilePosition,
    facing: Option<MovementFacing>,
) -> Result<TilePosition, SpellCastDisposition> {
    plans::player_spell_front(plan_position(caster), facing.map(direction).map(delta))
        .map(cast_position)
        .map_err(|_| SpellCastDisposition::Rejected)
}

pub fn ability<'a>(
    spell: &'a SpellDefinition,
    variant: Option<&DefinitionRef>,
) -> Result<&'a AbilityProfile, SpellCastDisposition> {
    rules::ability(spell, variant).map_err(|_| SpellCastDisposition::Rejected)
}

pub fn geometry(
    a: &AbilityProfile,
    origin: TilePosition,
    facing: Direction,
) -> Result<BTreeSet<TilePosition>, SpellCastDisposition> {
    plans::geometry(a, plan_position(origin), delta(facing))
        .map(|tiles| tiles.into_iter().map(cast_position).collect())
        .map_err(|_| SpellCastDisposition::Rejected)
}

pub fn facing_to(from: TilePosition, to: TilePosition) -> Direction {
    cast_direction(plans::facing_to(plan_position(from), plan_position(to)))
}

/// SPELL-TARGET-1: the geometry origin and facing of a held-target cast.
pub fn attack_target_origin(
    caster: TilePosition,
    target: TilePosition,
    directional: bool,
) -> Result<(TilePosition, Option<Direction>), SpellCastDisposition> {
    plans::attack_target_origin(plan_position(caster), plan_position(target), directional)
        .map(|(origin, facing)| (cast_position(origin), facing.map(cast_direction)))
        .map_err(|_| SpellCastDisposition::Rejected)
}

pub fn permits_self_origin(spell: &SpellDefinition) -> bool {
    matches!(spell.carrier, crate::spell::Carrier::Instant { .. })
        && spell.authored.as_ref().is_some_and(|profile| {
            let targeting = &profile.header.targeting;
            targeting.allow_on_self && targeting.cast_at_position == Some(true)
        })
        && matches!(
            spell.key.as_str(),
            "candidate:spell/death_echo"
                | "candidate:spell/divine_barrage"
                | "candidate:spell/divine_grenade"
                | "candidate:spell/ethereal_barrage"
                | "candidate:spell/thousand_fist_blows"
        )
}

pub fn held_target_profile(spell: &SpellDefinition) -> bool {
    matches!(spell.carrier, crate::spell::Carrier::Instant { .. })
        && spell.authored.as_ref().is_some_and(|profile| {
            let targeting = &profile.header.targeting;
            targeting.cast_at_position.is_some() && targeting.needs_target
        })
}

/// Resolve the exact visible target for cast preparation and USE refusal diagnosis.
pub fn resolve_attack_target(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    spell: &SpellDefinition,
    actor: ExactActorRef,
    caster: MovementLocalPosition,
    held: EntityRef,
    now: SemanticTimeMicros,
) -> Option<(ExactActorRef, TilePosition)> {
    let allow_player = held_target_profile(spell)
        || (spell.aggressive && spell.target_or_direction)
        || player_support_rune(spell)
        || selects_player_for_damage(spell)
        || matches!(
            spell.carrier,
            crate::spell::Carrier::Rune { item: 3165, .. }
        );
    let visible = runtime.visible_entities_naming(actor, held.identity);
    let target = visible
        .creatures
        .iter()
        .map(|c| (c.actor, c.generation))
        .chain(
            visible
                .players
                .iter()
                .filter(|player| {
                    allow_player
                        || (player.actor == actor
                            && matches!(
                                spell.carrier,
                                crate::spell::Carrier::Rune { item: 3152, .. }
                            ))
                })
                .map(|p| (p.actor, p.generation)),
        )
        .find_map(|(actor, generation)| {
            (actor.placement_identity() == held.identity && generation == held.generation)
                .then_some(actor)
        })?;
    if states.player_hidden_from(runtime, actor, target, now) {
        return None;
    }
    let seen = runtime.read_actor_position(target).ok()?.position();
    oteryn_gameplay_dispatch_core::gameplay_transport::attack::sees(caster, seen)
        .then(|| (target, tile(seen)))
}

pub fn element(key: &str) -> Result<Element, SpellCastDisposition> {
    Ok(match key {
        "physical" => Element::Physical,
        "energy" => Element::Energy,
        "fire" => Element::Fire,
        "death" => Element::Death,
        "ice" => Element::Ice,
        "earth" => Element::Earth,
        "holy" => Element::Holy,
        "healing" => Element::Healing,
        _ => return reject(),
    })
}

pub fn impact_asset_binding<'a>(
    spell: &SpellDefinition,
    damage_element: Option<Element>,
    authored: &'a str,
) -> &'a str {
    damage_element
        .and_then(|element| monk_bond_impact(spell, element))
        .unwrap_or(authored)
}

pub fn spell_damage_element(
    content: &NativeGameplayState,
    equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    spell: &SpellDefinition,
    damage_type: &str,
) -> Result<Element, SpellCastDisposition> {
    let base = element(damage_type)?;
    if base != Element::Physical || !uses_elemental_bond(spell) {
        return Ok(base);
    }
    monk_weapon_element(content, equipment)
}

pub fn monk_weapon_element(
    content: &NativeGameplayState,
    equipment: &crate::durability::character_equipment::EquipmentSnapshot,
) -> Result<Element, SpellCastDisposition> {
    use crate::content::ReferenceItemField as F;
    use crate::content::ReferenceModifierElement;
    use crate::content::ReferenceModifierParameter;
    use crate::content::ReferenceSkillModifierKind;
    use crate::content::ReferenceWeaponType;

    let base = Element::Physical;
    if equipment.content_digest != content.source_digest() {
        return reject();
    }
    // Crystal 201189f8 Monk spenders read the held fist weapon's elemental
    // bond. Oteryn's canonical weapon claim occupies hand 5.
    let Some(item) = equipment.items.iter().find(|item| item.slot == 5) else {
        return Ok(base);
    };
    let item = content
        .item_policy(
            &item.definition.production_key,
            &item.definition.revision_ref,
        )
        .ok_or(SpellCastDisposition::Rejected)?;
    let semantics = &item.record().semantics;
    if !matches!(&semantics.weapon, F::Known(weapon) if weapon.weapon_type == F::Known(ReferenceWeaponType::Fist))
    {
        return Ok(base);
    }
    let F::Known(group) = &semantics.skill_modifiers else {
        return Ok(base);
    };
    let F::Known(modifiers) = &group.modifiers else {
        return Ok(base);
    };
    Ok(modifiers
        .iter()
        .find(|modifier| modifier.kind == ReferenceSkillModifierKind::ElementalBond)
        .map_or(base, |modifier| match modifier.parameter {
            F::Known(ReferenceModifierParameter::Element(ReferenceModifierElement::Earth)) => {
                Element::Earth
            }
            F::Known(ReferenceModifierParameter::Element(ReferenceModifierElement::Energy)) => {
                Element::Energy
            }
            _ => base,
        }))
}

pub fn heals_health(effect: &ResolvedEffect) -> bool {
    match effect {
        ResolvedEffect::Heal { .. } => true,
        ResolvedEffect::ResolvedOther { profile, .. } => profile
            .condition
            .as_ref()
            .and_then(|c| c.regeneration.as_ref())
            .is_some_and(|r| r.health_gain.is_some_and(|gain| gain > 0)),
        _ => false,
    }
}

pub fn condition_kind(
    key: &str,
) -> Result<oteryn_gameplay_domain::domain::condition::ConditionType, SpellCastDisposition> {
    use oteryn_gameplay_domain::domain::condition::ConditionType as T;
    use oteryn_gameplay_domain::domain::condition::DotElement as E;
    Ok(match key {
        "paralyze" => T::Paralysis,
        "manashield" => T::ManaShield,
        "poison" => T::DamageOverTime(E::Poison),
        "fire" => T::DamageOverTime(E::Fire),
        "energy" => T::DamageOverTime(E::Energy),
        "bleeding" => T::DamageOverTime(E::Bleeding),
        "cursed" => T::DamageOverTime(E::Cursed),
        "dazzled" => T::DamageOverTime(E::Dazzled),
        "invisible" => T::Invisible,
        _ => return reject(),
    })
}

pub fn modify_conditions<S: Clone>(
    store: &mut oteryn_gameplay_foundation::foundation::condition::ConditionStore<S>,
    effects: &[ResolvedEffect],
    source: Option<S>,
    immunities: &[oteryn_gameplay_domain::domain::condition::ConditionType],
    facts: &oteryn_gameplay_foundation::foundation::condition::ApplicationFacts<'_>,
    shield_required: bool,
    (party_damage_bonus, vibrancy, player_source): (u32, u8, bool),
) -> Result<(), SpellCastDisposition> {
    use oteryn_gameplay_domain::domain::condition::ConditionRefusal;
    use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
    if shield_required
        && effects.iter().any(|effect| {
            matches!(effect, ResolvedEffect::RemoveCondition { condition } if condition == "manashield")
        })
    {
        crate::spell::actor_conditions::require_active_mana_shield(store, facts.now)?;
    }
    for effect in effects {
        match effect {
            ResolvedEffect::Damage { .. } | ResolvedEffect::Heal { .. } => {}
            ResolvedEffect::RemoveCondition { condition } => {
                store.remove_type(condition_kind(condition)?);
            }
            ResolvedEffect::ResolvedOther { profile, .. }
                if crate::spell::actor_conditions::is_presentation_only(profile) => {}
            ResolvedEffect::ResolvedOther {
                profile,
                dependencies,
            } if profile.operation == "condition" => {
                let mut definition =
                    crate::spell::actor_conditions::condition_definition(profile, dependencies)?;
                // The source condition retains its cast-time magnitude, as its fixed ticks
                // do for all other caster inputs. Repeated pulses never compound this bonus.
                if party_damage_bonus > 0 {
                    use oteryn_gameplay_domain::domain::condition::ConditionValues;
                    if let ConditionValues::DamageSequence {
                        element,
                        mut steps,
                        len,
                        delayed,
                    } = definition.values()
                    {
                        for step in steps.iter_mut().take(usize::from(len)) {
                            step.amount = u32::try_from(
                                u64::from(step.amount) * (100 + u64::from(party_damage_bonus))
                                    / 100,
                            )
                            .map_err(|_| SpellCastDisposition::Rejected)?;
                        }
                        definition = oteryn_gameplay_foundation::foundation::condition::ConditionDefinition::new(
                            definition.key(), definition.revision(), ConditionValues::DamageSequence { element, steps, len, delayed },
                        ).ok_or(SpellCastDisposition::Rejected)?;
                    }
                }
                let source_kind =
                    if definition.condition_type().is_negative() && !facts.target_is_player {
                        ConditionSourceKind::Player
                    } else {
                        ConditionSourceKind::SelfUse
                    };
                if crate::spell::source_player_conditions::deflect_equipped_paralysis(
                    store,
                    &definition,
                    vibrancy,
                    player_source,
                    facts,
                )
                .map_err(|_| SpellCastDisposition::Rejected)?
                {
                    continue;
                }
                match store.apply(&definition, source.clone(), source_kind, immunities, facts) {
                    Ok(_) | Err(ConditionRefusal::KeptCurrent) | Err(ConditionRefusal::Immune) => {}
                    Err(_) => return reject(),
                }
            }
            ResolvedEffect::ResolvedOther { profile, .. } if profile.operation == "create_item" => {
            }
            _ => return reject(),
        }
    }
    Ok(())
}

pub struct Output {
    pub batch: OwnerCombatBatch,
    pub magnitude: Option<PreparedMagnitudeOwner>,
    pub delayed: Vec<TimedCombatEffect>,
    pub presentation: crate::spell::spell_presentations::PreparedPresentation,
    pub items: Vec<OrdinaryItemCreation>,
    pub charge_spends: Vec<(u16, BTreeSet<[u8; 16]>)>,
}

#[allow(clippy::too_many_arguments)]
pub fn lower(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    content: &NativeGameplayState,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    owned: &OwnedCastFacts,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    rune: Option<&oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent>,
    legacy: Option<
        &oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse,
    >,
    named: Option<(
        ExactActorRef,
        &oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent,
    )>,
    before: &PlayerSpellState,
    paid: &PaidOrdinaryCast,
    _caster: &crate::spell::CasterState,
    operational: &OperationalCastFacts,
    bindings: &[LiveActorBinding],
    world: &World<Direction>,
    party: &Option<
        oteryn_gameplay_dispatch_core::gameplay_transport::party_spell_owner::SourcePartyWorld,
    >,
    pvp_targets: &[(ExactActorRef, bool)],
    equipment: &[SpellTargetEquipment],
    command: CommandRef,
    occurrence: &AbilityOccurrence,
    now: SemanticTimeMicros,
    draw: &mut dyn FnMut(i64, i64) -> i64,
) -> Result<Output, SpellCastDisposition> {
    // Party spells use the exact actors selected by the strong roster read.
    // The ordinary spatial bindings are limited to the caster's floor.
    let party_bindings;
    let bindings = if paid.resolution.party.is_empty() {
        bindings
    } else {
        let party = party.as_ref().ok_or(SpellCastDisposition::Rejected)?;
        party_bindings = paid
            .resolution
            .party
            .iter()
            .map(|member| {
                let (actor, _) = party
                    .actor_for_id(member.creature)
                    .ok_or(SpellCastDisposition::Rejected)?;
                Ok(LiveActorBinding {
                    source_id: member.creature,
                    actor,
                    target_atom: member.actor.clone(),
                })
            })
            .collect::<Result<Vec<_>, SpellCastDisposition>>()?;
        party_bindings.as_slice()
    };
    let mut applications: Vec<(u64, u64, Vec<ResolvedEffect>)> = Vec::new();
    let selected_ability = if matches!(spell.execution, Execution::PartyBuff(_)) {
        None
    } else {
        Some(ability(spell, paid.resolution.ability_variant.as_ref())?)
    };
    let geometry = selected_ability
        .map(|a| geometry(a, world.origin, world.direction))
        .transpose()?
        .unwrap_or_default();
    if !paid.resolution.chain.is_empty() {
        for hit in &paid.resolution.chain {
            applications.push((
                hit.hit.creature,
                hit.hit.delay_micros / 1000,
                hit.effects.clone(),
            ));
        }
    } else if !paid.resolution.party.is_empty() {
        for member in &paid.resolution.party {
            applications.push((member.creature, 0, member.effects.clone()));
        }
    } else {
        let has_area = selected_ability.is_some_and(|a| a.area.is_some());
        let front = if !has_area
            && operational.target.is_none()
            && !spell.self_target
            && spell.target_or_direction
        {
            let facing = runtime
                .read_actor_position(owned.binding().actor)
                .map_err(|_| SpellCastDisposition::Rejected)?
                .facing()
                .map(direction)
                .ok_or(SpellCastDisposition::TargetRequired)?;
            let (dx, dy) = delta(facing);
            Some(plan_position(offset(world.caster.position, dx, dy)?))
        } else {
            None
        };
        let area = has_area.then(|| geometry.iter().copied().map(plan_position).collect());
        let targets = rules::TargetSelection {
            area: area.as_ref(),
            target: operational
                .target
                .as_ref()
                .filter(|_| intent.target != SpellTarget::SelfOrigin)
                .map(|t| t.creature),
            caster: world.caster.id,
            self_target: spell.self_target,
            target_or_direction: spell.target_or_direction,
            front,
        }
        .select(
            world
                .creatures
                .iter()
                .map(|c| (c.id, plan_position(c.position))),
            &world.legal,
            |p| world.area_sight_clear(cast_position(p)),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
        // Source area combat computes one base roll before visiting its tiles.
        // Target mitigation remains independently resolved for each actual owner.
        for id in targets {
            applications.push((id, 0, paid.resolution.effects.clone()));
        }
    }
    if applications.iter().any(|(id, delay, effects)| {
        pvp_targets
            .iter()
            .any(|(a, _)| u64::from(a.actor_local_id()) == *id)
            && (*delay != 0
                || effects
                    .iter()
                    .any(|e| !matches!(e, ResolvedEffect::Damage { .. })
                        && !(matches!(spell.carrier, crate::spell::Carrier::Rune { item: 3165, .. })
                            && matches!(e, ResolvedEffect::ResolvedOther { profile, .. }
                                if profile.operation == "condition"
                                    && profile.condition.as_ref().is_some_and(|c| c.kind == "paralyze")))))
    }) {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    if applications.len() > crate::spell::combat_batch::MAX_EFFECTS {
        return reject();
    }
    #[cfg(any(test, feature = "test-support"))]
    eprintln!(
        "SEAM_EVIDENCE ordinary_combat_lower stage=applications_qualified applications={} geometry={}",
        applications.len(),
        geometry.len()
    );
    let harmony_heal_target =
        if paid.harmony_gain_healing.is_some() || paid.harmony_refund_healing.is_some() {
            let profile = crate::spell::actor_execution::harmony_gain_profile()?;
            let party_world = party.as_ref().ok_or(SpellCastDisposition::Rejected)?;
            let selected = oteryn_gameplay_spell_rules::native_actor_states::focus_healing_target(
                profile,
                party_world.caster_facts(),
                party_world.member_facts(),
            )
            .map_err(|_| SpellCastDisposition::Rejected)?;
            Some(
                party_world
                    .actor_for_id(selected)
                    .ok_or(SpellCastDisposition::Rejected)?
                    .0,
            )
        } else {
            None
        };
    let source_protected = runtime
        .current_player_reentry_protection(
            owned.binding().actor,
            command.game_session_id(),
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    if source_protected && harmony_heal_target.is_some_and(|target| target != owned.binding().actor)
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    if source_protected
        && applications.iter().any(|(id, _, effects)| {
            *id != world.caster.id
                && bindings
                    .iter()
                    .find(|b| b.source_id == *id)
                    .is_some_and(|b| !runtime.contains_live_creature(b.actor))
                && effects.iter().any(heals_health)
        })
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let mut hits = Vec::new();
    let mut healing = None;
    let mut damage_element = None;

    for (id, delay, effects) in &applications {
        for effect in effects {
            match effect {
                ResolvedEffect::Damage {
                    damage_type,
                    magnitude,
                } => {
                    let e = spell_damage_element(content, owned.equipment(), spell, damage_type)?;
                    if healing == Some(true) || damage_element.is_some_and(|old| old != e) {
                        return reject();
                    }
                    healing = Some(false);
                    damage_element = Some(e);
                    if *magnitude > 0 {
                        hits.push(MagnitudePlan {
                            target: *id,
                            magnitude: *magnitude,
                            bonus_percent: 0,
                            side_percent: None,
                            delay_ms: *delay,
                        });
                    }
                }
                ResolvedEffect::Heal { magnitude } => {
                    if healing == Some(false) {
                        return reject();
                    }
                    healing = Some(true);
                    damage_element = Some(Element::Healing);
                    if *magnitude > 0 {
                        hits.push(MagnitudePlan {
                            target: *id,
                            magnitude: *magnitude,
                            bonus_percent: 0,
                            side_percent: None,
                            delay_ms: *delay,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    let block_armor = rules::block_armor(spell).map_err(|_| SpellCastDisposition::Rejected)?
        && !uses_elemental_bond(spell);
    let source_delays = hits
        .iter()
        .map(|h| (h.target, h.delay_ms))
        .collect::<Vec<_>>();
    // The numerical owner qualifies original cast-time snapshots. The timer
    // retains the source delay independently and consumes no second payment.
    for hit in &mut hits {
        hit.delay_ms = 0;
    }
    let plan = NativeCombatPlan::Combat(CombatPlan {
        element: damage_element.unwrap_or(Element::Healing),
        area: None,
        hits,
        cooldown_ms: None,
        shared_cooldown: None,
        reduce_all_spell_cooldowns_ms: 0,
        block_armor,
        use_weapon_charges: false,
        weapon_missile: false,
        dispel_paralysis_targets: Vec::new(),
        resolve_critical_and_fatal_once: selected_ability.is_some_and(|a| a.area.is_some()),
    });
    let players = states
        .actors
        .iter()
        .filter(|(a, s, _)| states.get(runtime, *a, *s).is_some())
        .map(|(a, _, p)| (*a, p))
        .collect::<Vec<_>>();
    let has_magnitude = paid.resolution.chain.is_empty()
        && matches!(&plan,NativeCombatPlan::Combat(p) if !p.hits.is_empty());
    let mut magnitude = if has_magnitude {
        Some(
            PreparedMagnitudeOwner::qualify_pvp(
                runtime,
                before,
                owned.binding().actor,
                command.game_session_id(),
                owned.magnitude(),
                &plan,
                bindings,
                &players,
                now.get() / 1000,
                pvp_targets,
            )
            .map_err(|_| SpellCastDisposition::Rejected)?,
        )
    } else {
        None
    };
    if let Some(owner) = magnitude.as_mut() {
        if let Some(weapon) = owned.intrinsic_weapon_for_spell(spell, content) {
            owner.bind_intrinsic_weapon_damage(weapon);
        }
        owner
            .bind_native_health_observations(runtime, owned.native_health_observations())
            .map_err(|_| SpellCastDisposition::Rejected)?;
        owner
            .select_item_spell(spell)
            .map_err(|_| SpellCastDisposition::Rejected)?;
        crate::gameplay_transport::attack::charm_combat::select_spell_critical(
            states,
            runtime,
            charms,
            owned.binding().actor,
            command,
            owner,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    }
    let chain_bond = if spell.chain.is_some() && uses_elemental_bond(spell) {
        Some(match monk_weapon_element(content, owned.equipment())? {
            Element::Earth => "earth",
            Element::Energy => "energy",
            _ => "physical",
        })
    } else {
        None
    };
    let mut batch=OwnerCombatBatch{caster:owned.binding().actor,attacker:CharacterId::decode(&owned.binding().character).map_err(|_|SpellCastDisposition::Rejected)?,
        current_lease_generation:owned.binding().lease_generation,command,occurrence:occurrence.clone().into(),anchor:Some(paid.anchor.clone()),now_us:Some(now),now_ms:now.get()/1000,
        effects:Vec::new(),deferred:None,binding:serde_json::to_vec(&json!({"intent":match named {Some((_,parameter))=>source_parameter_intent(&parameter.intent,parameter)?,None=>source_cast_intent(intent,rune)},"source_named_target":named.map(|(a,_)|format!("{a:?}")),"parameter_result":if named.is_some(){Some(oteryn_protocol_oteryn::actor_spell_v2::encode_parameter_spell_cast_result(&oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastResult{disposition:SpellCastDisposition::Cast,feedback:None,editor:None}).map_err(|_|SpellCastDisposition::Rejected)?)}else{None},"source_definition":format!("{spell:?}"),
            "capture_format":"ordinary-owner-r21","pvp_targets":pvp_targets.iter().map(|(actor,black)|json!([crate::spell::combat_execution::actor_atom(*actor),black])).collect::<Vec<_>>(),"source_world_capture_digest":sha2::Sha256::digest(format!("{world:?}").as_bytes()).to_vec(),"source_hit_delays":source_delays,"source_chain_origins":paid.resolution.chain.iter().map(|hit|json!([hit.hit.creature,hit.hit.step,hit.hit.from.x,hit.hit.from.y,hit.hit.from.floor])).collect::<Vec<_>>(),"equipment_facts":format!("{:?}",owned.equipment()),
            "magnitude_facts":format!("{:?}",owned.magnitude()),"selected_variant":format!("{:?}",paid.resolution.ability_variant),
            "harmony_gained":paid.harmony_gained,"harmony_gain_healing_profile":if paid.harmony_gain_healing.is_some(){Some(crate::spell::actor_execution::harmony_gain_profile()?)}else{None},
            "source_party":party.as_ref().map(|p|format!("{:?}",p.source()))})).map_err(|_|SpellCastDisposition::Rejected)?};
    if let Some(bond) = chain_bond {
        let mut source: Value =
            serde_json::from_slice(&batch.binding).map_err(|_| SpellCastDisposition::Rejected)?;
        source["source_monk_chain_bond"] = json!(bond);
        batch.binding = serde_json::to_vec(&source).map_err(|_| SpellCastDisposition::Rejected)?;
    }
    let mut delayed = Vec::new();
    let mut ordinal = 0u16;
    let mut charge_spends = Vec::new();
    if has_magnitude {
        let mut next_hit = ordinal;
        let mut absorbed = Vec::new();
        let mut lowered = lower_native(
            runtime,
            batch,
            world.caster.id,
            &plan,
            bindings,
            ordinal,
            &mut |p, hit, target| {
                let mut spends = BTreeSet::new();
                let equipment = equipment.iter().find(|gear| gear.actor == target.actor);
                let result = magnitude
                    .as_mut()
                    .ok_or(Error::InvalidBatch)?
                    .finish_with_player_equipment(
                        p,
                        hit,
                        target,
                        draw,
                        &mut |damage, element| match equipment {
                            Some(gear) => gear.charges.mitigate(&mut spends, damage, element),
                            None => Some(damage),
                        },
                    )?;
                if result != (0, 0) {
                    if !spends.is_empty() {
                        charge_spends.push((next_hit, spends));
                    }
                    next_hit = next_hit.checked_add(1).ok_or(Error::InvalidBatch)?;
                } else if !spends.is_empty() {
                    absorbed.push((target.clone(), spends));
                }
                Ok(result)
            },
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
        if let Some(owner) = magnitude.as_mut() {
            owner
                .append_wheel_healing_echo(&mut lowered)
                .map_err(|_| SpellCastDisposition::Rejected)?;
        }
        // The generic lowerer omits zero damage. Keep an exact harm ordinal
        // when equipment absorbed everything so the charge still has its receipt.
        for (target, spends) in absorbed {
            let sub_ordinal = lowered.next_sub_ordinal;
            lowered.next_sub_ordinal = sub_ordinal
                .checked_add(1)
                .ok_or(SpellCastDisposition::Rejected)?;
            lowered.batch.effects.push(OwnerCombatEffect {
                target: target.actor,
                sub_ordinal,
                change: OwnerCombatChange::Damage {
                    target_atom: target.target_atom.clone(),
                    magnitude: 0,
                },
            });
            charge_spends.push((sub_ordinal, spends));
        }
        batch = lowered.batch;
        delayed = lowered.delayed;
        ordinal = lowered.next_sub_ordinal;
        let mut immediate = Vec::new();
        for effect in batch.effects.drain(..) {
            let id = bindings
                .iter()
                .find(|b| b.actor == effect.target)
                .ok_or(SpellCastDisposition::Rejected)?
                .source_id;
            let delay_ms = source_delays
                .iter()
                .find(|(target, _)| *target == id)
                .map(|(_, delay)| *delay)
                .unwrap_or(0);
            if delay_ms == 0 {
                immediate.push(effect)
            } else {
                delayed.push(TimedCombatEffect { delay_ms, effect })
            }
        }
        batch.effects = immediate;
    }
    if !paid.resolution.chain.is_empty() {
        // Only the selected exact recipients and source phases are captured at
        // cast time. The actual timer resolves numerical damage at its deadline.
        for (id, delay, effects) in &applications {
            let [ResolvedEffect::Damage { .. }] = effects.as_slice() else {
                return reject();
            };
            let target = bindings
                .iter()
                .find(|b| b.source_id == *id)
                .ok_or(SpellCastDisposition::Rejected)?;
            delayed.push(TimedCombatEffect {
                delay_ms: *delay,
                effect: OwnerCombatEffect {
                    target: target.actor,
                    sub_ordinal: ordinal,
                    change: OwnerCombatChange::Damage {
                        target_atom: target.target_atom.clone(),
                        magnitude: 0,
                    },
                },
            });
            ordinal = ordinal
                .checked_add(1)
                .ok_or(SpellCastDisposition::Rejected)?;
        }
    }
    let decision = oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(nonce(
        b"oteryn:ordinary-condition-occurrence:v1",
        batch.caster,
        command.game_session_id(),
        command.command_id().get(),
        &[],
    ));
    let stream =
        oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(content.source_digest());
    let application_targets = applications
        .iter()
        .map(|(id, _, _)| *id)
        .collect::<BTreeSet<_>>();
    let mut cues = Vec::new();
    let mut items = Vec::new();
    for (id, delay, effects) in applications {
        let target = bindings
            .iter()
            .find(|b| b.source_id == id)
            .ok_or(SpellCastDisposition::Rejected)?;
        let mut change = None;
        if runtime.contains_live_creature(target.actor) {
            let expected = runtime
                .companion_snapshot(target.actor)
                .map_err(|_| SpellCastDisposition::Rejected)?;
            let mut next = expected.state.clone();
            let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
                now: now.get(),
                base_speed: u16::try_from(next.policy.base_speed)
                    .map_err(|_| SpellCastDisposition::Rejected)?,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: source_protected,
                target_is_player: false,
                decision_root: &stream,
                occurrence: decision,
            };
            modify_conditions(
                &mut next.conditions,
                &effects,
                Some(batch.caster),
                &next.policy.condition_immunities,
                &facts,
                spell.authored.is_some() && spell.key == "candidate:spell/cancel_magic_shield",
                (
                    before.virtue_party_bonuses(now.get()).spell_damage,
                    0,
                    false,
                ),
            )?;
            if next.conditions != expected.state.conditions {
                change = Some(OwnerCombatChange::CompanionConditions(Box::new(
                    crate::foundation::runtime_actor_spell_types::CompanionConditionUpdate {
                        expected,
                        next,
                    },
                )));
            }
        } else {
            let (_, session, _) = states
                .entry_of(target.actor)
                .ok_or(SpellCastDisposition::Rejected)?;
            let actual = states
                .get(runtime, target.actor, *session)
                .ok_or(SpellCastDisposition::Rejected)?;
            let expected = actual.owned_conditions().clone();
            let mut next = expected.clone();
            let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
                now: now.get(),
                base_speed: u16::try_from(actual.owned_base_speed())
                    .map_err(|_| SpellCastDisposition::Rejected)?,
                mana_shield_capacity: 0,
                target_reentry_protected: runtime
                    .current_player_reentry_protection(target.actor, *session, now.get())
                    .map_err(|_| SpellCastDisposition::Rejected)?,
                source_reentry_protected: source_protected,
                target_is_player: true,
                decision_root: &stream,
                occurrence: decision,
            };
            modify_conditions(
                &mut next,
                &effects,
                Some(crate::spell::combat_execution::actor_atom(batch.caster)),
                &[],
                &facts,
                spell.authored.is_some() && spell.key == "candidate:spell/cancel_magic_shield",
                (
                    before.virtue_party_bonuses(now.get()).spell_damage,
                    actual.equipped_offence().paralysis_deflection_percent,
                    batch.caster != target.actor,
                ),
            )?;
            if next != expected {
                change = Some(OwnerCombatChange::PlayerConditions {
                    expected: Box::new(expected),
                    next: Box::new(next),
                });
            }
        }
        if let Some(change) = change {
            let effect = OwnerCombatEffect {
                target: target.actor,
                sub_ordinal: ordinal,
                change,
            };
            ordinal = ordinal
                .checked_add(1)
                .ok_or(SpellCastDisposition::Rejected)?;
            if delay == 0 {
                batch.effects.push(effect)
            } else {
                delayed.push(TimedCombatEffect {
                    delay_ms: delay,
                    effect,
                })
            }
        }
    }
    let source = spell
        .authored
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    if let Some(p) = &source.header.presentation {
        if let Some(binding) = &p.cast_cue {
            cues.push(LocatedCueRequest {
                binding: binding.clone(),
                target: CueTarget::Actor(batch.caster),
            });
        }
        if let Some(binding) = &p.impact_cue {
            for target in batch
                .effects
                .iter()
                .map(|e| (e.target.placement_identity(), e.target))
                .collect::<BTreeMap<_, _>>()
                .into_values()
            {
                cues.push(LocatedCueRequest {
                    binding: binding.clone(),
                    target: CueTarget::Actor(target),
                });
            }
        }
    }
    let selected_effects = rules::selected_effects(source, selected_ability)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let is_area = selected_ability.is_some_and(|a| a.area.is_some());
    let tile_target =
        matches!(intent.target, SpellTarget::Position(_)) && operational.target.is_none();
    for profile in selected_effects {
        if spell.chain.is_some() {
            continue; // Source chain combat presentations belong to its due turn.
        }
        if profile.operation == "create_item" {
            let item = profile
                .created_item
                .as_ref()
                .ok_or(SpellCastDisposition::Rejected)?;
            let preceding_items = items.len();
            for p in &geometry {
                if world
                    .tiles
                    .get(p)
                    .is_some_and(|t| t.present && !t.solid && !t.floor_change && !t.protection)
                    && world.area_sight_clear(*p)
                {
                    items.push(OrdinaryItemCreation {
                        position: *p,
                        item: item.clone(),
                    });
                }
            }
            if items.len() == preceding_items {
                return Err(SpellCastDisposition::TargetIllegal);
            }
        }
        if let Some(p) = &profile.presentation {
            if let Some(binding) = &p.caster_effect_asset_binding {
                cues.push(LocatedCueRequest {
                    binding: binding.clone(),
                    target: CueTarget::Actor(batch.caster),
                });
            }
            if let Some(binding) = &p.impact_asset_binding {
                let binding = impact_asset_binding(spell, damage_element, binding);
                if is_area || tile_target {
                    for tile in &geometry {
                        if world
                            .tiles
                            .get(tile)
                            .is_some_and(|t| t.present && !t.solid && !t.floor_change)
                            && world.area_sight_clear(*tile)
                        {
                            cues.push(LocatedCueRequest {
                                binding: binding.into(),
                                target: CueTarget::Tile(
                                    QualifiedCueTile::from_owners(room, runtime, cell(*tile)).map_err(|_reason| {
                    #[cfg(any(test, feature = "test-support"))]
                    eprintln!("SEAM_EVIDENCE ordinary_combat_lower stage=tile_cue_owner_refused reason={_reason:?}");
                    SpellCastDisposition::Rejected
                })?,
                                ),
                            });
                        }
                    }
                } else {
                    for id in &application_targets {
                        let target = bindings
                            .iter()
                            .find(|b| b.source_id == *id)
                            .ok_or(SpellCastDisposition::Rejected)?;
                        cues.push(LocatedCueRequest {
                            binding: binding.into(),
                            target: CueTarget::Actor(target.actor),
                        });
                    }
                }
            }
            if let Some(binding) = &p.projectile_asset_binding {
                if is_area || tile_target {
                    if world.tiles.get(&world.origin).is_some_and(|t| t.present) {
                        cues.push(LocatedCueRequest {
                            binding: binding.clone(),
                            target: CueTarget::Tile(
                                QualifiedCueTile::from_owners(room, runtime, cell(world.origin)).map_err(|_reason| {
                    #[cfg(any(test, feature = "test-support"))]
                    eprintln!("SEAM_EVIDENCE ordinary_combat_lower stage=tile_cue_owner_refused reason={_reason:?}");
                    SpellCastDisposition::Rejected
                })?,
                            ),
                        });
                    }
                } else {
                    for id in &application_targets {
                        let target = bindings
                            .iter()
                            .find(|b| b.source_id == *id)
                            .ok_or(SpellCastDisposition::Rejected)?;
                        cues.push(LocatedCueRequest {
                            binding: binding.clone(),
                            target: CueTarget::Actor(target.actor),
                        });
                    }
                }
            }
        }
    }
    if !items.is_empty() {
        let mut capture: Value =
            serde_json::from_slice(&batch.binding).map_err(|_| SpellCastDisposition::Rejected)?;
        capture["ordinary_item_creations"] = json!(format!("{items:?}"));
        batch.binding = serde_json::to_vec(&capture).map_err(|_| SpellCastDisposition::Rejected)?;
    }
    let mut heal_ordinal = ordinal;
    let mut healing_members = party
        .as_ref()
        .map(|p| p.member_facts().to_vec())
        .unwrap_or_default();
    let mut healing_caster = party.as_ref().map(|p| p.caster_facts());
    for healing in [
        paid.harmony_gain_healing.as_ref(),
        paid.harmony_refund_healing.as_ref(),
    ] {
        let Some(healing) = healing else {
            continue;
        };
        let target = if let (Some(world), Some(caster)) = (party.as_ref(), healing_caster) {
            let selected = oteryn_gameplay_spell_rules::native_actor_states::focus_healing_target(
                crate::spell::actor_execution::harmony_gain_profile()?,
                caster,
                &healing_members,
            )
            .map_err(|_| SpellCastDisposition::Rejected)?;
            Some(
                world
                    .actor_for_id(selected)
                    .ok_or(SpellCastDisposition::Rejected)?
                    .0,
            )
        } else {
            harmony_heal_target
        };
        let start = batch.effects.len();
        if let Some(cue) = append_harmony_gain_healing(
            &mut batch,
            Some(healing),
            target,
            heal_ordinal,
            delayed.len(),
            draw,
        )? {
            if target != Some(batch.caster) {
                cues.push(LocatedCueRequest {
                    binding: cue.binding.clone(),
                    target: CueTarget::Actor(batch.caster),
                });
            }
            cues.push(cue);
        }
        // The refund is a second Harmony gain. Re-select its ally after the spent-charge
        // heal, using effective capped HP, just as two successive source transitions do.
        for effect in &batch.effects[start..] {
            if let OwnerCombatChange::Heal { magnitude, .. } = effect.change {
                let amount =
                    u64::try_from(magnitude).map_err(|_| SpellCastDisposition::Rejected)?;
                for member in &mut healing_members {
                    if member.id == u64::from(effect.target.actor_local_id()) {
                        member.health = member.health.saturating_add(amount).min(member.max_health);
                    }
                }
                if let Some(caster) = healing_caster.as_mut()
                    && caster.id == u64::from(effect.target.actor_local_id())
                {
                    caster.health = caster.health.saturating_add(amount).min(caster.max_health);
                }
            }
        }
        heal_ordinal = heal_ordinal
            .checked_add(
                u16::try_from(batch.effects.len() - start)
                    .map_err(|_| SpellCastDisposition::Rejected)?,
            )
            .ok_or(SpellCastDisposition::Rejected)?;
    }
    #[cfg(any(test, feature = "test-support"))]
    eprintln!(
        "SEAM_EVIDENCE ordinary_combat_lower stage=presentation_prepare cues={} applications={} magnitude_hits={}",
        cues.len(),
        application_targets.len(),
        source_delays.len()
    );
    if let (Some(legacy), Some(rune)) = (legacy, rune) {
        crate::gameplay_transport::rune_use_bridge::replay::bind_batch(&mut batch, legacy, rune)?;
    }
    let presentation = states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .prepare_source_definition(runtime, content, intent.spell, spell, &mut batch, cues)
        .map_err(|_reason| {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!(
                "SEAM_EVIDENCE ordinary_combat_lower stage=presentation_refused reason={_reason:?}"
            );
            SpellCastDisposition::Rejected
        })?;
    Ok(Output {
        batch,
        magnitude,
        delayed,
        presentation,
        items,
        charge_spends,
    })
}

/// Lower only the already selected, source-qualified gained-charge heal. The
/// caller retains the strong party/current owner proofs; this does not resolve
/// membership or authorize a commit.
pub fn append_harmony_gain_healing(
    batch: &mut OwnerCombatBatch,
    healing: Option<&oteryn_gameplay_spell_rules::native_actor_states::HealingRollPlan>,
    target: Option<ExactActorRef>,
    ordinal: u16,
    delayed_count: usize,
    draw: &mut dyn FnMut(i64, i64) -> i64,
) -> Result<Option<LocatedCueRequest>, SpellCastDisposition> {
    let Some(healing) = healing else {
        return Ok(None);
    };
    let target = target.ok_or(SpellCastDisposition::Rejected)?;
    let target_count = if target == batch.caster { 1 } else { 2 };
    if batch
        .effects
        .len()
        .checked_add(delayed_count)
        .and_then(|count| count.checked_add(target_count))
        .ok_or(SpellCastDisposition::Rejected)?
        > crate::spell::combat_batch::MAX_EFFECTS
    {
        return Err(SpellCastDisposition::Rejected);
    }
    let profile = crate::spell::actor_execution::harmony_gain_profile()?;
    let binding = profile["presentation"]["effect_asset_binding"]
        .as_str()
        .ok_or(SpellCastDisposition::Rejected)?;
    let self_ordinal = ordinal
        .checked_add(1)
        .ok_or(SpellCastDisposition::Rejected)?;
    let magnitude = healing
        .draw_normal(draw)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    batch.effects.push(OwnerCombatEffect {
        target,
        sub_ordinal: ordinal,
        change: OwnerCombatChange::Heal {
            target_atom: crate::spell::combat_execution::actor_atom(target),
            magnitude,
        },
    });
    if target != batch.caster {
        batch.effects.push(OwnerCombatEffect {
            target: batch.caster,
            sub_ordinal: self_ordinal,
            change: OwnerCombatChange::Heal {
                target_atom: crate::spell::combat_execution::actor_atom(batch.caster),
                magnitude,
            },
        });
    }
    Ok(Some(LocatedCueRequest {
        binding: binding.into(),
        target: CueTarget::Actor(target),
    }))
}
