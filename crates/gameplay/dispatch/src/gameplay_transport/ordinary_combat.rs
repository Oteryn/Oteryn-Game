//! Ordinary authored abilities use the same retained, fenced source transaction
//! as native combat. Actor identities, map flags and target predecessors come
//! from the actual owners; the client supplies only a spatial proposal.
use super::*;
use crate::gameplay_transport::spell_presentations::{
    CueTarget, LocatedCueRequest, QualifiedCueTile, monk_bond_impact, uses_elemental_bond,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    pvp_live::{PvpPairReads, SpellProtection, SpellPvp, SpellTargetEquipment},
};
use crate::spell::ResolvedEffect;
use crate::spell::cast::PaidOrdinaryCast;
use crate::spell::chain::{ChainCreature, ChainStart, ChainWorld};
use crate::spell::combat_batch::{OwnerCombatChange, OwnerCombatEffect, TimedCombatEffect};
use crate::spell::executable_catalog::{AbilityProfile, DefinitionRef};
use crate::spell::native_combat::{CombatPlan, Element, MagnitudePlan};
use sha2::Digest;

#[derive(Debug, Clone)]
pub(super) struct OrdinaryItemCreation {
    pub(super) position: TilePosition,
    pub(super) item: DefinitionRef,
}

fn caster_front(
    caster: TilePosition,
    facing: Option<MovementFacing>,
) -> Result<TilePosition, SpellCastDisposition> {
    plans::player_spell_front(plan_position(caster), facing.map(direction).map(delta))
        .map(cast_position)
        .map_err(|_| SpellCastDisposition::Rejected)
}

pub use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::applicable;
use oteryn_gameplay_spell_rules::dispatch_plans::rune_use::{
    player_support_rune, selects_player_for_damage,
};
use oteryn_gameplay_spell_rules::dispatch_plans::{geometry as plans, ordinary_combat as rules};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

fn ability<'a>(
    spell: &'a SpellDefinition,
    variant: Option<&DefinitionRef>,
) -> Result<&'a AbilityProfile, SpellCastDisposition> {
    rules::ability(spell, variant).map_err(|_| SpellCastDisposition::Rejected)
}
fn geometry(
    a: &AbilityProfile,
    origin: TilePosition,
    facing: Direction,
) -> Result<BTreeSet<TilePosition>, SpellCastDisposition> {
    plans::geometry(a, plan_position(origin), delta(facing))
        .map(|tiles| tiles.into_iter().map(cast_position).collect())
        .map_err(|_| SpellCastDisposition::Rejected)
}
fn facing_to(from: TilePosition, to: TilePosition) -> Direction {
    cast_direction(plans::facing_to(plan_position(from), plan_position(to)))
}
/// SPELL-TARGET-1: the geometry origin and facing of a held-target cast.
fn attack_target_origin(
    caster: TilePosition,
    target: TilePosition,
    directional: bool,
) -> Result<(TilePosition, Option<Direction>), SpellCastDisposition> {
    plans::attack_target_origin(plan_position(caster), plan_position(target), directional)
        .map(|(origin, facing)| (cast_position(origin), facing.map(cast_direction)))
        .map_err(|_| SpellCastDisposition::Rejected)
}

pub(in crate::gameplay_transport) fn permits_self_origin(spell: &SpellDefinition) -> bool {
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

fn held_target_profile(spell: &SpellDefinition) -> bool {
    matches!(spell.carrier, crate::spell::Carrier::Instant { .. })
        && spell.authored.as_ref().is_some_and(|profile| {
            let targeting = &profile.header.targeting;
            targeting.cast_at_position.is_some() && targeting.needs_target
        })
}

/// Resolve the exact visible target for cast preparation and USE refusal diagnosis.
pub(in crate::gameplay_transport) fn resolve_attack_target(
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
            crate::spell::Carrier::Rune { item, .. } if item == RUNE_TARGETS.paralyze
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
                                crate::spell::Carrier::Rune { item, .. } if item == RUNE_TARGETS.self_target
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
    crate::gameplay_transport::attack::sees(caster, seen).then(|| (target, tile(seen)))
}

pub use oteryn_gameplay_spell_rules::ordinary_combat::World;

fn element(key: &str) -> Result<Element, SpellCastDisposition> {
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
fn impact_asset_binding<'a>(
    spell: &SpellDefinition,
    damage_element: Option<Element>,
    authored: &'a str,
) -> &'a str {
    damage_element
        .and_then(|element| monk_bond_impact(spell, element))
        .unwrap_or(authored)
}

fn spell_damage_element(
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

pub(super) fn monk_weapon_element(
    content: &NativeGameplayState,
    equipment: &crate::durability::character_equipment::EquipmentSnapshot,
) -> Result<Element, SpellCastDisposition> {
    use crate::content::{
        ReferenceItemField as F, ReferenceModifierElement, ReferenceModifierParameter,
        ReferenceSkillModifierKind, ReferenceWeaponType,
    };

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

fn heals_health(effect: &ResolvedEffect) -> bool {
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
fn condition_kind(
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
fn modify_conditions<S: Clone>(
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

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare(
    reads: &mut CastReads<'_, '_>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &SpellItemAuthority,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    owned: &OwnedCastFacts,
    book: &SpellBook,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    command: CommandRef,
    occurrence: AbilityOccurrence,
    training_occurrence: BuildOccurrence,
    now: SemanticTimeMicros,
    rune: Option<&oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent>,
    legacy: Option<&super::super::super::rune_use_bridge::LegacyRuneUse>,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    pvp: SpellPvp<'_>,
    protection: &mut SpellProtection,
    refusal_detail: &mut Option<oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail>,
    draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<PreparedNativeCombatCast, SpellCastDisposition> {
    prepare_inner(
        reads,
        owner,
        authority,
        runtime,
        states,
        room,
        objects,
        content,
        charms,
        owned,
        book,
        spell,
        intent,
        command,
        occurrence,
        training_occurrence,
        now,
        rune,
        legacy,
        None,
        attack_target,
        pvp,
        protection,
        refusal_detail,
        draw,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_named(
    tx: &mut Transaction<'_, Postgres>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &SpellItemAuthority,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    owned: &OwnedCastFacts,
    book: &SpellBook,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    command: CommandRef,
    occurrence: AbilityOccurrence,
    training_occurrence: BuildOccurrence,
    now: SemanticTimeMicros,
    parameter: &oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent,
    proposal: &super::super::parameter_cast::QualifiedNamedPlayer,
    protection: &mut SpellProtection,
    draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<PreparedNativeCombatCast, SpellCastDisposition> {
    proposal
        .validate(runtime, authority)
        .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    let named_target = proposal.actor();
    if parameter.intent != *intent
        || intent.target != SpellTarget::None
        || intent.aim_at_target
        || spell.aggressive
        || spell
            .authored
            .as_ref()
            .is_none_or(|p| p.header.targeting.parameter != "player_name")
        || states
            .entry_of(named_target)
            .and_then(|(actor, session, _)| states.get(runtime, *actor, *session))
            .is_none()
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let p = runtime
        .read_actor_position(named_target)
        .map_err(|_| SpellCastDisposition::TargetIllegal)?
        .position();
    let resolved = SpellCastIntent {
        target: SpellTarget::Position(oteryn_protocol_oteryn::actor_spell::SpellTargetPosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        }),
        ..*intent
    };
    prepare_inner(
        &mut CastReads::Stored(tx),
        owner,
        authority,
        runtime,
        states,
        room,
        objects,
        content,
        charms,
        owned,
        book,
        spell,
        &resolved,
        command,
        occurrence,
        training_occurrence,
        now,
        None,
        None,
        Some((named_target, parameter)),
        None,
        SpellPvp {
            modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes::default(),
            reads: &PvpPairReads::default(),
        },
        protection,
        &mut None,
        draw,
    )
    .await
}

#[path = "ordinary_combat/prepare.rs"]
mod preparation;
use preparation::prepare_inner;
pub(in crate::gameplay_transport) use preparation::{
    Aim, aim, aim_point, aimed_origin, planned_reads,
};

struct Output {
    batch: OwnerCombatBatch,
    magnitude: Option<PreparedMagnitudeOwner>,
    delayed: Vec<TimedCombatEffect>,
    presentation: crate::gameplay_transport::spell_presentations::PreparedPresentation,
    items: Vec<OrdinaryItemCreation>,
    charge_spends: Vec<(u16, BTreeSet<[u8; 16]>)>,
}
#[allow(clippy::too_many_arguments)]
fn lower(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    content: &NativeGameplayState,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    owned: &OwnedCastFacts,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    rune: Option<&oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent>,
    legacy: Option<&super::super::super::rune_use_bridge::LegacyRuneUse>,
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
    party: &Option<crate::gameplay_transport::party_spell_owner::SourcePartyWorld>,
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
                        && !(matches!(spell.carrier, crate::spell::Carrier::Rune { item, .. } if item == RUNE_TARGETS.paralyze)
                            && matches!(e, ResolvedEffect::ResolvedOther { profile, .. }
                                if profile.operation == "condition"
                                    && profile.condition.as_ref().is_some_and(|c| c.kind == "paralyze")))))
    }) {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    if applications.len() > crate::spell::combat_batch::MAX_EFFECTS {
        return reject();
    }
    #[cfg(test)]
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
                    #[cfg(test)]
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
                    #[cfg(test)]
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
    #[cfg(test)]
    eprintln!(
        "SEAM_EVIDENCE ordinary_combat_lower stage=presentation_prepare cues={} applications={} magnitude_hits={}",
        cues.len(),
        application_targets.len(),
        source_delays.len()
    );
    if let (Some(legacy), Some(rune)) = (legacy, rune) {
        super::super::super::rune_use_bridge::bind_batch(&mut batch, legacy, rune)?;
    }
    let presentation = states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .prepare_source_definition(runtime, content, intent.spell, spell, &mut batch, cues)
        .map_err(|_reason| {
            #[cfg(test)]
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
fn append_harmony_gain_healing(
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

#[cfg(test)]
mod tests {
    #![allow(clippy::items_after_test_module)]
    #![allow(clippy::panic)]
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::spell::cast::prepare_ordinary_owner_cast_with_caster;
    fn source(key: &str) -> SpellDefinition {
        let catalog: Value = serde_json::from_slice(include_bytes!(
            "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
        ))
        .unwrap();
        let row = catalog["bundles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["bundle"]["spell"]["identity"]["key"] == key)
            .unwrap();
        oteryn_gameplay_content::content::spell_data::authoring::spell_from_bundle(
            &row["bundle"],
            &row["dependencies"],
        )
        .unwrap()
    }

    #[test]
    fn crystal_equipment_monk_spenders_select_bond_and_impact()
    -> Result<(), Box<dyn std::error::Error>> {
        check_monk_bond(
            &[
                ("i50167", Element::Earth, "green_tigerclash"),
                ("i3277", Element::Physical, "white_tigerclash"),
                ("i50251", Element::Energy, "pink_tigerclash"),
                ("i50157", Element::Earth, "green_tigerclash"),
                ("i51119", Element::Earth, "green_tigerclash"),
                ("i50159", Element::Energy, "pink_tigerclash"),
                ("i50166", Element::Energy, "pink_tigerclash"),
                ("i50171", Element::Energy, "pink_tigerclash"),
            ],
            &["tiger_clash", "greater_tiger_clash", "devastating_knockout"],
        )
    }

    #[test]
    fn crystal_equipment_monk_jabs_select_bond_and_impact() -> Result<(), Box<dyn std::error::Error>>
    {
        check_monk_bond(
            &[("i50167", Element::Earth, "green_tigerclash")],
            &["swift_jab", "double_jab", "forceful_uppercut"],
        )
    }

    #[test]
    fn crystal_monk_area_spells_use_their_distinct_bond_impacts()
    -> Result<(), Box<dyn std::error::Error>> {
        for (spell, impact) in [
            ("greater_flurry_of_blows", "pink_flurryofblows"),
            ("mystic_repulse", "pink_energypulse"),
            ("thousand_fist_blows", "green_flurryofblows"),
        ] {
            check_monk_bond(&[("i50251", Element::Energy, impact)], &[spell])?;
        }
        Ok(())
    }

    fn check_monk_bond(
        weapons: &[(&str, Element, &str)],
        spells: &[&str],
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::native_gameplay::{
            NativeGameplayInput, compile_native_gameplay, decode,
        };
        use crate::durability::{
            character_equipment::{EquipmentSnapshot, EquippedItem},
            item_mint::TypedDefinitionRef,
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let room = crate::content::qualify_native_entry_room(
            crate::content::native_gameplay_test_world_id()?,
        )?;
        let artifact = compile_native_gameplay(room.compiled(), &input)?;
        let state = decode(&artifact.server_artifact)?.state;
        let mut equipment = EquipmentSnapshot {
            character: [1; 16],
            content_digest: state.source_digest(),
            character_revision: 1,
            revision: 1,
            combat_mode: None,
            items: vec![EquippedItem {
                wear: None,
                slot: 5,
                item_instance_id: [2; 16],
                tier: 0,
                quantity: 1,
                state_revision: 1,
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i50167".into(),
                    revision_ref: "definition-r1".into(),
                },
            }],
        };
        for &(weapon, expected, cue) in weapons {
            equipment.items[0].definition.production_key = format!("oteryn:item.tibia.{weapon}");
            for key in spells {
                let key = format!("candidate:spell/{key}");
                let spell = state
                    .spell_book()
                    .spells
                    .iter()
                    .find(|spell| spell.key == key)
                    .ok_or("published Monk spell")?;
                let (damage_type, authored_impact) = spell
                    .authored
                    .as_ref()
                    .and_then(|source| {
                        source.dependencies.effects.iter().find_map(|effect| {
                            Some((
                                effect.damage_type.as_deref()?,
                                effect
                                    .presentation
                                    .as_ref()?
                                    .impact_asset_binding
                                    .as_deref()?,
                            ))
                        })
                    })
                    .ok_or("published spell damage and impact")?;
                let actual = spell_damage_element(&state, &equipment, spell, damage_type)
                    .map_err(|error| format!("{error:?}"))?;
                assert_eq!(actual, expected, "{key} with {weapon}");
                assert_eq!(
                    impact_asset_binding(spell, Some(actual), authored_impact),
                    format!("canary.appearance:effect/{cue}"),
                    "{key} with {weapon}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn ordinary_builder_pure_policy_prepare_preserves_wheel_gate_and_gain_cap() {
        use crate::spell::cast::CharacterCastFacts;
        use crate::spell::{CasterState, Vocation};
        let pos = |x| TilePosition { x, y: 0, floor: 7 };
        let world = World {
            origin: pos(1),
            sight_origin: pos(0),
            direction: Direction::East,
            caster: ChainCreature {
                id: 1,
                actor: "actor:monk".into(),
                position: pos(0),
            },
            creatures: vec![ChainCreature {
                id: 2,
                actor: "creature:target".into(),
                position: pos(1),
            }],
            legal: BTreeSet::from([2]),
            sight: BTreeSet::from([(pos(0), pos(1))]),
            tiles: BTreeMap::new(),
        };
        let operational = OperationalCastFacts {
            caster_position: pos(0),
            target_position: Some(pos(1)),
            target: Some(crate::spell::target::CastTarget {
                caster: 1,
                creature: 2,
                actor: "creature:target".into(),
                master: None,
            }),
            line_of_sight_clear: Some(true),
            direction_available: true,
            wheel_unlocked: None,
            in_protection_zone: false,
            target_tile_solid: Some(false),
            target_tile_creature: Some(true),
        };
        for key in [
            "chained_penance",
            "double_jab",
            "forceful_uppercut",
            "greater_flurry_of_blows",
            "mystic_repulse",
            "swift_jab",
            "thousand_fist_blows",
        ] {
            let spell = source(&format!("candidate:spell/{key}"));
            assert_eq!(spell.harmony_role, Some(crate::spell::HarmonyRole::Builder));
            let book = crate::spell::SpellBook::canonical(vec![spell.clone()]).unwrap();
            for charges in [0, 4, 5] {
                let mut state = PlayerSpellState::new(
                    CharacterCastFacts {
                        vocation: Vocation::Monk,
                        level: 600,
                        magic_level: 100,
                        max_health: 5000,
                        max_mana: 10000,
                        max_soul: 100,
                    },
                    charges,
                    0,
                )
                .unwrap();
                state
                    .make_playable(SemanticTimeMicros::from_micros(0))
                    .unwrap();
                let caster = CasterState {
                    harmony_multiplier: state.owned_harmony_multiplier(&spell).unwrap(),
                    vocation: Vocation::Monk,
                    level: 600,
                    magic_level: 100,
                    premium: crate::spell::CasterPremium::Current,
                    mana: 10000,
                    max_mana: 10000,
                    soul: 100,
                    learned: BTreeSet::from([spell.key.clone()]),
                    attack_skill: 100,
                    attack_value: 10,
                    attack_factor: 1.0,
                    shielding_skill: 100,
                    melee_weapon: true,
                    shield_defense: Some(100),
                };
                let before = state.clone();
                let mut draws = 0;
                let result = prepare_ordinary_owner_cast_with_caster(
                    &book,
                    &state,
                    &spell,
                    &operational,
                    SemanticTimeMicros::from_micros(1000),
                    &caster,
                    None,
                    Some((
                        &world,
                        ChainStart {
                            target: Some(2),
                            attacked: None,
                        },
                    )),
                    &mut |minimum, _| {
                        draws += 1;
                        minimum
                    },
                );
                // No Wheel owner input was supplied. Preserve the real gate;
                // do not fabricate unlock evidence to turn this into a success.
                if spell
                    .authored
                    .as_ref()
                    .is_some_and(|p| p.header.requirements.wheel_unlock == Some(true))
                {
                    assert!(
                        matches!(&result, Err(SpellCastDisposition::Rejected)),
                        "{key}"
                    );
                    assert_eq!(draws, 0, "{key}");
                    assert_eq!(state, before, "{key}");
                }
                let paid = if spell
                    .authored
                    .as_ref()
                    .is_some_and(|p| p.header.requirements.wheel_unlock == Some(true))
                {
                    // Explicit pure current-policy input, not a real Wheel
                    // producer/read or owned build admission qualification.
                    let mut unit_policy = operational.clone();
                    unit_policy.wheel_unlocked = Some(true);
                    prepare_ordinary_owner_cast_with_caster(
                        &book,
                        &state,
                        &spell,
                        &unit_policy,
                        SemanticTimeMicros::from_micros(1000),
                        &caster,
                        None,
                        Some((
                            &world,
                            ChainStart {
                                target: Some(2),
                                attacked: None,
                            },
                        )),
                        &mut |minimum, _| minimum,
                    )
                    .unwrap_or_else(|e| {
                        panic!("{key} with explicit unit policy at {charges}: {e:?}")
                    })
                } else {
                    result.unwrap_or_else(|e| panic!("{key} at {charges} charges: {e:?}"))
                };
                let gained = u8::from(charges < 5);
                assert_eq!(state, before);
                assert_eq!(paid.harmony_gained, gained, "{key}");
                assert_eq!(paid.harmony_gain_healing.is_some(), gained > 0, "{key}");
                assert_eq!(
                    paid.next.vitals().harmony,
                    u32::from(charges + gained),
                    "{key}"
                );
                assert_eq!(paid.next.revision(), state.revision() + 1, "{key}");
                assert_eq!(
                    paid.next.vitals().mana,
                    10000 - paid.anchor.paid_mana,
                    "{key}"
                );
                assert_eq!(
                    paid.anchor.paid_mana,
                    crate::spell::mana_cost(&spell, &caster),
                    "{key}"
                );
            }
        }
    }

    struct CmsOwnerFixture {
        runtime: ChannelRuntimeV1,
        states: ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        spell: SpellDefinition,
        book: crate::spell::SpellBook,
        before: PlayerSpellState,
    }

    fn cms_owner_fixture(shield: bool) -> CmsOwnerFixture {
        let (mut runtime, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(32);
        runtime.initialize_first_entry_position(actor).unwrap();
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Sorcerer,
                    level: 200,
                    magic_level: 0,
                    max_health: 2000,
                    max_mana: 2000,
                    max_soul: 100,
                },
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        if shield {
            crate::spell::actor_conditions::apply_combat_change(
                states.get_mut(&runtime, actor, session).unwrap(),
                &OwnerCombatChange::ManaShield(crate::spell::combat_batch::ManaShieldState {
                    capacity: 300,
                    expires_ms: 2000,
                }),
                0,
            )
            .unwrap();
        }
        let before = states.get(&runtime, actor, session).unwrap().clone();
        let spell = source("candidate:spell/cancel_magic_shield");
        assert!(spell.authored.is_some());
        assert!(matches!(spell.execution, Execution::Effects(_)));
        assert!(spell.premium);
        let book = crate::spell::SpellBook::canonical(vec![spell.clone()]).unwrap();
        CmsOwnerFixture {
            runtime,
            states,
            actor,
            session,
            spell,
            book,
            before,
        }
    }

    fn cms_source_prepare(
        f: &CmsOwnerFixture,
        now: u64,
        draw: &mut dyn FnMut(i64, i64) -> i64,
    ) -> Result<PaidOrdinaryCast, SpellCastDisposition> {
        let before = f.states.get(&f.runtime, f.actor, f.session).unwrap();
        let facts = before.character_facts();
        // Pure entitlement input for this numerical/condition consumer test;
        // the actual canonical source header is intact. Not premium admission proof.
        let caster = crate::spell::CasterState {
            harmony_multiplier: before.owned_harmony_multiplier(&f.spell).unwrap(),
            vocation: facts.vocation,
            level: facts.level,
            magic_level: 0,
            premium: crate::spell::CasterPremium::Current,
            mana: before.vitals().mana,
            max_mana: facts.max_mana,
            soul: before.vitals().soul,
            learned: BTreeSet::new(),
            attack_skill: 10,
            attack_value: 7,
            attack_factor: 1.0,
            shielding_skill: 10,
            melee_weapon: false,
            shield_defense: None,
        };
        let p = f.runtime.read_actor_position(f.actor).unwrap().position();
        let operational = OperationalCastFacts {
            caster_position: TilePosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            },
            target_position: None,
            target: None,
            line_of_sight_clear: Some(true),
            direction_available: false,
            wheel_unlocked: None,
            in_protection_zone: false,
            target_tile_solid: Some(false),
            target_tile_creature: Some(true),
        };
        prepare_ordinary_owner_cast_with_caster(
            &f.book,
            before,
            &f.spell,
            &operational,
            SemanticTimeMicros::from_micros(now),
            &caster,
            None,
            None,
            draw,
        )
    }

    /// Calls the actual source condition-lowering consumer used by production
    /// lower, then returns its genuine PlayerConditions + paid batch to real owners.
    fn cms_source_condition_batch(
        f: &CmsOwnerFixture,
        paid: &PaidOrdinaryCast,
        now: u64,
    ) -> Result<OwnerCombatBatch, SpellCastDisposition> {
        let expected = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .owned_conditions()
            .clone();
        let mut next = expected.clone();
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([31; 32]);
        let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
            now,
            base_speed: 110,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes([32; 16]),
        };
        modify_conditions(
            &mut next,
            &paid.resolution.effects,
            Some(crate::spell::combat_execution::actor_atom(f.actor)),
            &[],
            &facts,
            true,
            (0, 0, false),
        )?;
        Ok(OwnerCombatBatch {
            caster: f.actor,
            attacker: CharacterId::decode(&[
                1, 0x90, 0, 0, 0, 40, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 40,
            ])
            .unwrap(),
            current_lease_generation: 1,
            command: CommandRef::new(f.session, crate::foundation::CommandId::new(1).unwrap()),
            occurrence: AbilityOccurrence::new(
                "spell-cast:cms-owner",
                crate::ability::RevisionSet::new(
                    "rules:1",
                    "content:1",
                    "world:1",
                    "formula:1",
                    "sim:1",
                )
                .unwrap(),
            )
            .unwrap()
            .into(),
            binding: b"{\"canonical_cms_condition_consumer\":true}".to_vec(),
            anchor: Some(paid.anchor.clone()),
            now_us: Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now)),
            now_ms: now / 1000,
            deferred: None,
            effects: vec![OwnerCombatEffect {
                target: f.actor,
                sub_ordinal: 0,
                change: OwnerCombatChange::PlayerConditions {
                    expected: Box::new(expected),
                    next: Box::new(next),
                },
            }],
        })
    }

    #[test]
    fn ordinary_cms_source_prepare_requires_active_shield_before_draw_or_payment() {
        for scenario in 0..4 {
            let mut f = cms_owner_fixture(scenario != 0);
            if scenario == 2 {
                crate::spell::actor_conditions::apply_combat_change(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    &OwnerCombatChange::ConsumeManaShield {
                        expected_capacity: 300,
                        amount: 300,
                    },
                    1000,
                )
                .unwrap();
            }
            if scenario == 3 {
                // A real condition application in the future of the cast clock.
                crate::spell::actor_conditions::remove_condition(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    "manashield",
                )
                .unwrap();
                crate::spell::actor_conditions::apply_combat_change(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    &OwnerCombatChange::ManaShield(crate::spell::combat_batch::ManaShieldState {
                        capacity: 300,
                        expires_ms: 2000,
                    }),
                    1500,
                )
                .unwrap();
            }
            let before = f
                .states
                .get(&f.runtime, f.actor, f.session)
                .unwrap()
                .clone();
            let mut draws = 0;
            let now = if scenario == 1 { 2_000_000 } else { 1_000_000 };
            let result = cms_source_prepare(&f, now, &mut |minimum, _| {
                draws += 1;
                minimum
            });
            assert_eq!(
                result.err(),
                Some(if scenario == 3 {
                    SpellCastDisposition::Rejected
                } else {
                    SpellCastDisposition::TargetIllegal
                })
            );
            assert_eq!(draws, 0);
            assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&before));
        }
    }

    #[test]
    fn ordinary_cms_source_lower_rechecks_current_capacity_without_owner_mutation() {
        for scenario in 0..3 {
            let mut f = cms_owner_fixture(true);
            let paid =
                cms_source_prepare(&f, 1_000_000, &mut |_, _| panic!("CMS has no RNG")).unwrap();
            if scenario == 0 {
                crate::spell::actor_conditions::remove_condition(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    "manashield",
                )
                .unwrap();
            } else if scenario == 2 {
                crate::spell::actor_conditions::apply_combat_change(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    &OwnerCombatChange::ConsumeManaShield {
                        expected_capacity: 300,
                        amount: 300,
                    },
                    1000,
                )
                .unwrap();
            }
            let before = f
                .states
                .get(&f.runtime, f.actor, f.session)
                .unwrap()
                .clone();
            let now = if scenario == 1 { 2_000_000 } else { 1_000_000 };
            assert_eq!(
                cms_source_condition_batch(&f, &paid, now).err(),
                Some(SpellCastDisposition::TargetIllegal)
            );
            assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&before));
        }
    }

    #[test]
    fn ordinary_cms_source_removes_active_shield_pays_once_and_replays() {
        let mut f = cms_owner_fixture(true);
        let paid = cms_source_prepare(&f, 1_000_000, &mut |_, _| panic!("CMS has no RNG")).unwrap();
        assert_eq!(paid.anchor.paid_mana, 50);
        let batch = cms_source_condition_batch(&f, &paid, 1_000_000).unwrap();
        let staged = f.runtime.stage_spell_batch(&batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &batch, Some(paid.next.clone())).unwrap();
        assert_eq!(
            f.states.get(&f.runtime, f.actor, f.session),
            Some(&f.before)
        );
        assert!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
                .unwrap()
                .applied
        );
        let after = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        assert_eq!(after.vitals().mana, 1950);
        assert_eq!(after.revision(), f.before.revision() + 1);
        assert_eq!(after.owned_conditions().mana_shield_at(1_000_000), None);
        let replay = f.runtime.stage_spell_batch(&batch).unwrap();
        assert!(
            !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
                .unwrap()
                .applied
        );
        assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&after));
    }

    #[test]
    fn ordinary_cms_source_stale_condition_predecessor_rolls_back_removal_and_payment() {
        let mut f = cms_owner_fixture(true);
        let paid = cms_source_prepare(&f, 1_000_000, &mut |_, _| panic!("CMS has no RNG")).unwrap();
        let batch = cms_source_condition_batch(&f, &paid, 1_000_000).unwrap();
        let staged = f.runtime.stage_spell_batch(&batch).unwrap();
        let proof = stage_player_batch(&f.runtime, &f.states, &batch, Some(paid.next)).unwrap();
        crate::spell::actor_conditions::apply_combat_change(
            f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
            &OwnerCombatChange::ConsumeManaShield {
                expected_capacity: 300,
                amount: 1,
            },
            1000,
        )
        .unwrap();
        let current = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        assert!(matches!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)),
            Err(Error::SnapshotChanged)
        ));
        assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&current));
        assert_eq!(current.vitals().mana, 1999);
        assert_eq!(
            current.owned_conditions().mana_shield_at(1_000_000),
            Some(299)
        );
        assert_eq!(current.revision(), f.before.revision());
    }

    struct BuilderOwnerFixture {
        runtime: ChannelRuntimeV1,
        states: ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        target: ExactActorRef,
        paid: PaidOrdinaryCast,
        batch: OwnerCombatBatch,
        before: PlayerSpellState,
    }

    fn builder_owner_fixture(charges: u8) -> BuilderOwnerFixture {
        use crate::gameplay_transport::actor_spell::tests::{runtime_with_capacity, wound};
        use crate::spell::cast::CharacterCastFacts;
        use crate::spell::{CasterState, Vocation};
        let (mut runtime, actor, session) = runtime_with_capacity(31, 3);
        runtime
            .initialize_movement_test_position(
                actor,
                MovementLocalPosition {
                    x: 10,
                    y: 10,
                    floor: 7,
                },
            )
            .unwrap();
        // admit_test_creature binds target_identity to this creature key, not its placement atom.
        let target = runtime
            .admit_test_creature(MovementLocalPosition {
                x: 11,
                y: 10,
                floor: 7,
            })
            .unwrap();
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                CharacterCastFacts {
                    vocation: Vocation::Monk,
                    level: 200,
                    magic_level: 0,
                    max_health: 2000,
                    max_mana: 2000,
                    max_soul: 100,
                },
                (charges, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        wound(&mut states, actor, session, 10);
        let before = states.get(&runtime, actor, session).unwrap().clone();
        let spell = source("candidate:spell/swift_jab");
        // Genuine free/no-learning source header: no premium/group/party proof is fabricated.
        assert!(!spell.premium);
        assert!(!spell.learning_required);
        let book = crate::spell::SpellBook::canonical(vec![spell.clone()]).unwrap();
        let caster = CasterState {
            harmony_multiplier: crate::spell::harmony::HarmonyMultiplier::ONE,
            vocation: Vocation::Monk,
            level: 200,
            magic_level: 0,
            premium: crate::spell::CasterPremium::NotCurrent,
            mana: 2000,
            max_mana: 2000,
            soul: 100,
            learned: BTreeSet::new(),
            attack_skill: 10,
            attack_value: 7,
            attack_factor: 1.0,
            shielding_skill: 10,
            melee_weapon: true,
            shield_defense: None,
        };
        let position = |actor| {
            let p = runtime.read_actor_position(actor).unwrap().position();
            TilePosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            }
        };
        let operational = OperationalCastFacts {
            caster_position: position(actor),
            target_position: Some(position(target)),
            target: Some(crate::spell::target::CastTarget {
                caster: u64::from(actor.actor_local_id()),
                creature: u64::from(target.actor_local_id()),
                actor: "test:creature".into(),
                master: None,
            }),
            line_of_sight_clear: Some(true),
            direction_available: true,
            wheel_unlocked: None,
            in_protection_zone: false,
            target_tile_solid: Some(false),
            target_tile_creature: Some(true),
        };
        let now = SemanticTimeMicros::from_micros(100_000);
        let paid = prepare_ordinary_owner_cast_with_caster(
            &book,
            &before,
            &spell,
            &operational,
            now,
            &caster,
            None,
            None,
            &mut |minimum, _| minimum,
        )
        .unwrap();
        let magnitude = paid
            .resolution
            .effects
            .iter()
            .find_map(|e| {
                if let ResolvedEffect::Damage { magnitude, .. } = e {
                    Some(*magnitude)
                } else {
                    None
                }
            })
            .expect("genuine Swift Jab damage");
        let occurrence = AbilityOccurrence::new(
            "spell-cast:builder-owner",
            crate::ability::RevisionSet::new(
                "rules:1",
                "content:1",
                "world:1",
                "formula:1",
                "sim:1",
            )
            .unwrap(),
        )
        .unwrap();
        let batch = OwnerCombatBatch {
            caster: actor,
            attacker: CharacterId::decode(&[
                1, 0x90, 0, 0, 0, 40, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 40,
            ])
            .unwrap(),
            current_lease_generation: 1,
            command: CommandRef::new(session, crate::foundation::CommandId::new(1).unwrap()),
            occurrence: occurrence.into(),
            binding: b"builder-current-owner-boundary".to_vec(),
            anchor: Some(paid.anchor.clone()),
            now_us: None,
            now_ms: 100,
            deferred: None,
            effects: vec![OwnerCombatEffect {
                target,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: "test:creature".into(),
                    magnitude,
                },
            }],
        };
        BuilderOwnerFixture {
            runtime,
            states,
            actor,
            session,
            target,
            paid,
            batch,
            before,
        }
    }

    fn builder_target_health(f: &BuilderOwnerFixture) -> i64 {
        f.runtime
            .creature_combat_facts(f.target, 100)
            .unwrap()
            .health
    }

    #[test]
    fn pkg8_virtue_healing_receipt_reports_only_missing_hp() {
        use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
        let mut f = builder_owner_fixture(0);
        let healing = oteryn_gameplay_spell_rules::native_actor_states::HealingRollPlan {
            bounds: oteryn_gameplay_spell_rules::native_actor_states::MagnitudeBounds {
                minimum: 10000,
                maximum: 10000,
            },
            sustain_percent_after_draw: 0,
        };
        append_harmony_gain_healing(
            &mut f.batch,
            Some(&healing),
            Some(f.actor),
            1,
            0,
            &mut |low, _| low,
        )
        .unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        let receipt = proof.health_receipt(f.actor, 1).unwrap();
        assert_eq!(receipt.health_before, 10);
        assert_eq!(
            receipt.health_after,
            i64::from(f.before.character_facts().max_health)
        );
        assert_eq!(
            receipt.health_after - receipt.health_before,
            i64::from(f.before.character_facts().max_health - 10)
        );
    }

    #[test]
    fn pkg8_virtue_healing_draw_has_normal_quartile() {
        let mut f = builder_owner_fixture(0);
        let healing = oteryn_gameplay_spell_rules::native_actor_states::HealingRollPlan {
            bounds: oteryn_gameplay_spell_rules::native_actor_states::MagnitudeBounds {
                minimum: 100,
                maximum: 1100,
            },
            sustain_percent_after_draw: 0,
        };
        append_harmony_gain_healing(
            &mut f.batch,
            Some(&healing),
            Some(f.actor),
            1,
            0,
            &mut |low, high| low + (high - low) / 4,
        )
        .unwrap();
        let OwnerCombatChange::Heal { magnitude, .. } = f.batch.effects.last().unwrap().change
        else {
            panic!("heal");
        };
        assert!(
            (400..500).contains(&magnitude),
            "normal lower quartile: {magnitude}"
        );
    }

    #[test]
    fn news_8944_builder_heals_monk_and_ally_in_one_commit_and_replays_once() {
        use crate::gameplay_transport::actor_spell::tests::wound;
        let mut f = builder_owner_fixture(3);
        let session = GameSessionId::decode(&{
            let mut bytes = *f.session.as_bytes();
            bytes[15] ^= 1;
            bytes
        })
        .unwrap();
        let reservation = f.runtime.reserve_fresh_session(session).unwrap();
        let ally = f.runtime.commit_fresh_session(reservation).unwrap();
        f.runtime
            .initialize_movement_test_position(
                ally,
                MovementLocalPosition {
                    x: 10,
                    y: 11,
                    floor: 7,
                },
            )
            .unwrap();
        f.states
            .initialize(
                &f.runtime,
                ally,
                session,
                f.before.character_facts(),
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        wound(&mut f.states, ally, session, 50);
        let healing = f.paid.harmony_gain_healing.as_ref().unwrap();
        let amount = healing.finish_draw(healing.bounds.minimum).unwrap() as u32;
        let mut draws = 0;
        append_harmony_gain_healing(
            &mut f.batch,
            Some(healing),
            Some(ally),
            1,
            0,
            &mut |minimum, _| {
                draws += 1;
                minimum
            },
        )
        .unwrap();
        assert_eq!(draws, 1);
        assert_eq!(f.batch.effects.len(), 3);
        let staged = f.runtime.stage_spell_batch(&f.batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        assert!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
                .unwrap()
                .applied
        );
        let monk_after = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        let ally_after = f.states.get(&f.runtime, ally, session).unwrap().clone();
        assert_eq!(monk_after.vitals().health, 10 + amount);
        assert_eq!(ally_after.vitals().health, 50 + amount);
        assert_eq!(monk_after.vitals().mana, 1997);
        assert_eq!(monk_after.vitals().harmony, 4);
        let replay = f.runtime.stage_spell_batch(&f.batch).unwrap();
        assert!(
            !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
                .unwrap()
                .applied
        );
        assert_eq!(
            f.states.get(&f.runtime, f.actor, f.session),
            Some(&monk_after)
        );
        assert_eq!(f.states.get(&f.runtime, ally, session), Some(&ally_after));
    }

    #[test]
    fn news_8944_two_target_heal_requires_capacity_before_drawing() {
        let mut f = builder_owner_fixture(3);
        let before = format!("{:?}", f.batch);
        // One damage effect plus the two healing effects would exceed the
        // batch limit when all but one remaining slots are delayed work.
        let delayed = crate::spell::combat_batch::MAX_EFFECTS - 2;
        assert!(
            append_harmony_gain_healing(
                &mut f.batch,
                f.paid.harmony_gain_healing.as_ref(),
                Some(f.target),
                1,
                delayed,
                &mut |_, _| panic!("capacity refusal must precede the healing roll"),
            )
            .is_err()
        );
        assert_eq!(format!("{:?}", f.batch), before);
    }

    #[test]
    fn ordinary_builder_lowered_self_heal_commits_damage_payment_harmony_once_and_replays() {
        let mut f = builder_owner_fixture(3);
        let original_target = builder_target_health(&f);
        let healing = f.paid.harmony_gain_healing.as_ref().unwrap();
        let amount = healing.finish_draw(healing.bounds.minimum).unwrap() as u32;
        let cue = append_harmony_gain_healing(
            &mut f.batch,
            Some(healing),
            Some(f.actor),
            1,
            0,
            &mut |minimum, _| minimum,
        )
        .unwrap();
        assert!(cue.is_some());
        assert_eq!(f.batch.effects.len(), 2);
        let staged = f.runtime.stage_spell_batch(&f.batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        assert_eq!(
            f.states.get(&f.runtime, f.actor, f.session),
            Some(&f.before)
        );
        assert!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
                .unwrap()
                .applied
        );
        let after = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        assert_eq!(
            (
                after.vitals().health,
                after.vitals().mana,
                after.vitals().harmony
            ),
            (10 + amount, 1997, 4)
        );
        assert_eq!(after.revision(), f.before.revision() + 1);
        let after_target = builder_target_health(&f);
        assert!(after_target < original_target);
        let replay = f.runtime.stage_spell_batch(&f.batch).unwrap();
        assert!(
            !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
                .unwrap()
                .applied
        );
        assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&after));
        assert_eq!(builder_target_health(&f), after_target);
    }

    #[test]
    fn ordinary_builder_at_cap_lowers_no_heal_but_commits_single_damage_payment() {
        let mut f = builder_owner_fixture(5);
        assert_eq!(f.paid.harmony_gained, 0);
        assert!(f.paid.harmony_gain_healing.is_none());
        assert!(
            append_harmony_gain_healing(&mut f.batch, None, None, 1, 0, &mut |_, _| panic!(
                "cap must not draw a passive heal"
            ))
            .unwrap()
            .is_none()
        );
        assert_eq!(f.batch.effects.len(), 1);
        let staged = f.runtime.stage_spell_batch(&f.batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        assert!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
                .unwrap()
                .applied
        );
        let after = f.states.get(&f.runtime, f.actor, f.session).unwrap();
        assert_eq!(
            (
                after.vitals().health,
                after.vitals().mana,
                after.vitals().harmony
            ),
            (10, 1997, 5)
        );
        assert_eq!(after.revision(), f.before.revision() + 1);
    }

    #[test]
    fn ordinary_builder_stale_player_predecessor_rolls_back_damage_heal_payment_and_harmony() {
        let mut f = builder_owner_fixture(3);
        let target_before = builder_target_health(&f);
        append_harmony_gain_healing(
            &mut f.batch,
            f.paid.harmony_gain_healing.as_ref(),
            Some(f.actor),
            1,
            0,
            &mut |minimum, _| minimum,
        )
        .unwrap();
        let staged = f.runtime.stage_spell_batch(&f.batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        f.states
            .get_mut(&f.runtime, f.actor, f.session)
            .unwrap()
            .advance_batch_revision()
            .unwrap();
        let current = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        assert!(matches!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)),
            Err(Error::SnapshotChanged)
        ));
        assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&current));
        assert_eq!(
            (
                current.vitals().health,
                current.vitals().mana,
                current.vitals().harmony
            ),
            (10, 2000, 3)
        );
        assert_eq!(builder_target_health(&f), target_before);
    }

    #[test]
    fn ordinary_builder_missing_selected_heal_target_refuses_before_draw_without_batch_mutation() {
        let mut f = builder_owner_fixture(3);
        let before = format!("{:?}", f.batch);
        let mut draws = 0;
        assert!(
            append_harmony_gain_healing(
                &mut f.batch,
                f.paid.harmony_gain_healing.as_ref(),
                None,
                1,
                0,
                &mut |minimum, _| {
                    draws += 1;
                    minimum
                }
            )
            .is_err()
        );
        assert_eq!(draws, 0);
        assert_eq!(format!("{:?}", f.batch), before);
        assert_eq!(
            f.states.get(&f.runtime, f.actor, f.session),
            Some(&f.before)
        );
        assert_eq!(builder_target_health(&f), 20);
    }

    #[test]
    fn genuine_lightning_selects_and_pays_once_without_cast_time_draw_then_uses_due_stats() {
        use crate::spell::cast::CharacterCastFacts;
        use crate::spell::{CasterState, Vocation};
        let spell = source("candidate:spell/lightning");
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Sorcerer,
                level: 100,
                magic_level: 50,
                max_health: 500,
                max_mana: 5000,
                max_soul: 100,
            },
            0,
            0,
        )
        .unwrap();
        state
            .apply_owner_premium_transition(true, Some(100_000_000))
            .unwrap();
        let mut caster = CasterState {
            harmony_multiplier: crate::spell::harmony::HarmonyMultiplier::ONE,
            vocation: Vocation::Sorcerer,
            level: 100,
            magic_level: 50,
            premium: crate::spell::CasterPremium::Current,
            mana: 5000,
            max_mana: 5000,
            soul: 100,
            learned: BTreeSet::new(),
            attack_skill: 10,
            attack_value: 7,
            attack_factor: 1.0,
            shielding_skill: 10,
            melee_weapon: false,
            shield_defense: None,
        };
        let at = |x| TilePosition { x, y: 0, floor: 7 };
        let world = World {
            origin: at(1),
            sight_origin: at(0),
            direction: Direction::East,
            caster: ChainCreature {
                id: 1,
                actor: "actor:caster".into(),
                position: at(0),
            },
            creatures: [2, 3]
                .map(|id| ChainCreature {
                    id,
                    actor: format!("actor:{id}"),
                    position: at(i32::try_from(id - 1).unwrap()),
                })
                .to_vec(),
            legal: BTreeSet::from([2, 3]),
            sight: BTreeSet::from([(at(0), at(1)), (at(0), at(2)), (at(1), at(2))]),
            tiles: (0..=2)
                .map(|x| {
                    (
                        at(x),
                        TileFlags {
                            present: true,
                            protection: false,
                            solid: false,
                            floor_change: false,
                            projectile: false,
                        },
                    )
                })
                .collect(),
        };
        let facts = OperationalCastFacts {
            caster_position: at(0),
            target_position: Some(at(1)),
            target: Some(crate::spell::target::CastTarget {
                caster: 1,
                creature: 2,
                actor: "actor:2".into(),
                master: None,
            }),
            line_of_sight_clear: Some(true),
            direction_available: true,
            wheel_unlocked: None,
            in_protection_zone: false,
            target_tile_solid: Some(false),
            target_tile_creature: Some(true),
        };
        let before = state.clone();
        let mut cast_draws = 0;
        let book = crate::spell::SpellBook::canonical(vec![spell.clone()]).unwrap();
        let paid = prepare_ordinary_owner_cast_with_caster(
            &book,
            &state,
            &spell,
            &facts,
            SemanticTimeMicros::from_micros(1000),
            &caster,
            None,
            Some((
                &world,
                ChainStart {
                    target: Some(2),
                    attacked: None,
                },
            )),
            &mut |minimum, _| {
                cast_draws += 1;
                minimum
            },
        )
        .unwrap();
        assert_eq!(cast_draws, 0);
        assert_eq!(state, before);
        assert_eq!(
            paid.anchor.paid_mana,
            crate::spell::mana_cost(&spell, &caster)
        );
        assert_eq!(paid.next.vitals().mana, 5000 - paid.anchor.paid_mana);
        assert_eq!(paid.resolution.chain.len(), 2);
        assert_eq!(paid.resolution.chain[0].hit.delay_micros, 0);
        assert_eq!(paid.resolution.chain[1].hit.delay_micros, 50_000);
        let mut due_draws = 0;
        let mut due = |_, maximum| {
            due_draws += 1;
            maximum
        };
        let first =
            crate::spell::cast::resolve_ordinary_due_effects(&spell, &caster, 0, &mut due).unwrap();
        caster.magic_level = 100;
        caster.mana = 0; // A due callback never repeats initial resource eligibility.
        let second =
            crate::spell::cast::resolve_ordinary_due_effects(&spell, &caster, 1, &mut due).unwrap();
        assert_eq!(due_draws, 2);
        let amount = |effects: &[ResolvedEffect]| match &effects[0] {
            ResolvedEffect::Damage { magnitude, .. } => *magnitude,
            _ => panic!("source damage"),
        };
        assert!(amount(&second) > amount(&first));
        assert_eq!(paid.next.vitals().mana, 5000 - paid.anchor.paid_mana);
    }

    #[test]
    fn c11_sorcerer_party_bonus_scales_every_retained_ignite_tick_once() {
        use oteryn_gameplay_domain::domain::condition::ConditionValues;
        use oteryn_gameplay_foundation::foundation::condition::{ApplicationFacts, ConditionStore};
        let spell = source("candidate:spell/ignite");
        let dependencies = &spell.authored.as_ref().unwrap().dependencies;
        let profile = dependencies
            .effects
            .iter()
            .find(|p| p.operation == "condition")
            .unwrap();
        let effects = [ResolvedEffect::ResolvedOther {
            profile: profile.clone(),
            dependencies: dependencies.clone(),
        }];
        let mut store = ConditionStore::<String>::new();
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([31; 32]);
        let facts = ApplicationFacts {
            now: 0,
            base_speed: 100,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: false,
            decision_root: &root,
            occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes([32; 16]),
        };
        modify_conditions(
            &mut store,
            &effects,
            Some("caster".into()),
            &[],
            &facts,
            false,
            (8, 0, false),
        )
        .unwrap();
        let ConditionValues::DamageSequence { steps, len, .. } =
            store.instances()[0].definition().values()
        else {
            panic!("Ignite damage sequence");
        };
        assert_eq!(len, 1);
        assert_eq!(
            (steps[0].amount, steps[0].repetitions, steps[0].interval_ms),
            (48, 25, 3000)
        );
    }

    #[test]
    fn source_presentation_only_has_no_state_effect_and_substituted_condition_is_refused() {
        let spell = source("candidate:spell/aura_of_exposed_weakness");
        let mut effect = spell.authored.as_ref().unwrap().dependencies.effects[0].clone();
        assert!(crate::spell::actor_conditions::is_presentation_only(
            &effect
        ));
        effect.duration_ms = Some(1000);
        assert!(!crate::spell::actor_conditions::is_presentation_only(
            &effect
        ));
    }
}

/// Source chain recipient selection is retained, while getCombatDamage and
/// target mitigation run in its due owner turn (combat.cpp 1469,1497).
/// The timer retains this resulting typed effect before a potentially committing
/// retry; it never requests another resource debit or cooldown successor.
#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) async fn prepare_due(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    owned: &OwnedCastFacts,
    spell: &SpellDefinition,
    target: ExactActorRef,
    step: u32,
    bond: Option<Element>,
    command: CommandRef,
    _occurrence: &AbilityOccurrence,
    now: SemanticTimeMicros,
    draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<(OwnerCombatEffect, PreparedMagnitudeOwner), SpellCastDisposition> {
    let b = owned.binding();
    let binding = runtime.binding();
    if b.session != command.game_session_id()
        || authority.command() != command
        || authority.character_id_bytes() != b.character
        || authority.compatible_content_digest() != content.source_digest()
        || b.content_digest != runtime.content_pin().server_artifact_digest()
        || authority.runtime_scope() != binding.runtime_scope()
        || authority.scope_generation() != binding.scope_generation().get()
        || !spell.aggressive
        || spell.chain.is_none()
        || target == b.actor
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let before = states
        .get(runtime, b.actor, b.session)
        .ok_or(SpellCastDisposition::Rejected)?;
    let caster = owned
        .numerical_caster(
            before,
            spell,
            content,
            before.owned_harmony_multiplier(spell)?,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let creature = runtime
        .companion_snapshot(target)
        .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    if creature.health <= 0
        || creature.state.master.is_some()
        || !creature.state.policy.flags.attackable
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let caster_position = tile(
        runtime
            .read_actor_position(b.actor)
            .map_err(|_| SpellCastDisposition::Rejected)?
            .position(),
    );
    let target_position = tile(
        runtime
            .read_actor_position(target)
            .map_err(|_| SpellCastDisposition::Rejected)?
            .position(),
    );
    for position in [caster_position, target_position] {
        let tile = read_tile(tx, authority, room, runtime, objects, position).await?;
        if !tile.present || tile.protection || tile.floor_change || tile.solid {
            return Err(SpellCastDisposition::TargetIllegal);
        }
    }
    let target_id = u64::from(target.actor_local_id());
    let bindings = vec![
        LiveActorBinding {
            source_id: u64::from(b.actor.actor_local_id()),
            actor: b.actor,
            target_atom: crate::spell::combat_execution::actor_atom(b.actor),
        },
        LiveActorBinding {
            source_id: target_id,
            actor: target,
            target_atom: runtime
                .creature_spell_target_atom(target)
                .map_err(|_| SpellCastDisposition::Rejected)?,
        },
    ];
    let numerical_plan =
        |effects: Vec<ResolvedEffect>| -> Result<NativeCombatPlan, SpellCastDisposition> {
            let [
                ResolvedEffect::Damage {
                    damage_type,
                    magnitude,
                },
            ] = effects.as_slice()
            else {
                return reject();
            };
            Ok(NativeCombatPlan::Combat(CombatPlan {
                element: bond.map_or_else(|| element(damage_type), Ok)?,
                area: None,
                hits: vec![MagnitudePlan {
                    target: target_id,
                    magnitude: *magnitude,
                    bonus_percent: 0,
                    side_percent: None,
                    delay_ms: 0,
                }],
                cooldown_ms: None,
                shared_cooldown: None,
                reduce_all_spell_cooldowns_ms: 0,
                block_armor: !uses_elemental_bond(spell)
                    && spell
                        .authored
                        .as_ref()
                        .ok_or(SpellCastDisposition::Rejected)?
                        .dependencies
                        .effects
                        .iter()
                        .any(|e| {
                            e.mitigated_by
                                .as_ref()
                                .is_some_and(|v| v.iter().any(|s| s == "armor"))
                        }),
                use_weapon_charges: false,
                weapon_missile: false,
                dispel_paralysis_targets: Vec::new(),
                resolve_critical_and_fatal_once: false,
            }))
        };
    let wheel = crate::spell::wheel_formula::WheelFormulaMagic::from_position(
        owned,
        runtime,
        before,
        now.get(),
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let preview = numerical_plan(crate::spell::cast::resolve_ordinary_due_effects_with_wheel(
        spell,
        &caster,
        step,
        &mut |minimum, _| minimum,
        wheel,
    )?)?;
    let players = [(b.actor, before)];
    let qualify = |plan: &NativeCombatPlan| {
        PreparedMagnitudeOwner::qualify(
            runtime,
            before,
            b.actor,
            b.session,
            owned.magnitude(),
            plan,
            &bindings,
            &players,
            now.get() / 1000,
        )
        .map_err(|_| SpellCastDisposition::Rejected)
        .and_then(|mut owner| {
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
                states, runtime, charms, b.actor, command, &mut owner,
            )
            .map_err(|_| SpellCastDisposition::Rejected)?;
            Ok(owner)
        })
    };
    let mut preview_owner = qualify(&preview)?;
    let NativeCombatPlan::Combat(preview_combat) = &preview else {
        return reject();
    };
    preview_owner
        .finish(
            &preview,
            &preview_combat.hits[0],
            &bindings[1],
            &mut |minimum, _| minimum,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let plan = numerical_plan(crate::spell::cast::resolve_ordinary_due_effects_with_wheel(
        spell, &caster, step, draw, wheel,
    )?)?;
    let mut magnitude = qualify(&plan)?;
    let NativeCombatPlan::Combat(combat) = &plan else {
        return reject();
    };
    let (amount, healing) = magnitude
        .finish_with_damage_healing(&plan, &combat.hits[0], &bindings[1], draw)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    Ok((
        OwnerCombatEffect {
            target,
            sub_ordinal: 0,
            change: if healing > 0 {
                OwnerCombatChange::DamageWithHealing {
                    target_atom: bindings[1].target_atom.clone(),
                    damage: amount,
                    healing,
                }
            } else {
                OwnerCombatChange::Damage {
                    target_atom: bindings[1].target_atom.clone(),
                    magnitude: amount,
                }
            },
        },
        magnitude,
    ))
}

/// Resolve chain walking effects against the actual due grid and target position.
/// Selection preserves its original `from`; the source reads the recipient's
/// current position at callback, then emits the target effect even without a path.
#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) async fn due_chain_presentations(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    spell: &SpellDefinition,
    from: TilePosition,
    target: ExactActorRef,
    bond: Option<Element>,
) -> Result<Vec<LocatedCueRequest>, SpellCastDisposition> {
    let spec = spell.chain.as_ref().ok_or(SpellCastDisposition::Rejected)?;
    let to = tile(
        runtime
            .read_actor_position(target)
            .map_err(|_| SpellCastDisposition::TargetIllegal)?
            .position(),
    );
    let mut cues = Vec::new();
    let bond_cue = bond.and_then(|element| monk_bond_impact(spell, element));
    if let Some(binding) = bond_cue.or(spec.asset_binding.as_deref()) {
        let mut tiles = BTreeMap::new();
        if from.floor == to.floor {
            let radius = i32::try_from(crate::spell::chain::CHAIN_PATH_SEARCH_TILES)
                .map_err(|_| SpellCastDisposition::Rejected)?;
            for y in -radius..=radius {
                for x in -radius..=radius {
                    let p = offset(from, x, y)?;
                    tiles.insert(
                        p,
                        read_tile(tx, authority, room, runtime, objects, p).await?,
                    );
                }
            }
        }
        let world = World {
            origin: from,
            sight_origin: from,
            direction: Direction::North,
            caster: ChainCreature {
                id: 0,
                actor: String::new(),
                position: from,
            },
            creatures: Vec::new(),
            legal: BTreeSet::new(),
            sight: BTreeSet::new(),
            tiles,
        };
        let mut path = world.path(from, to).unwrap_or_default();
        path.push(to);
        for position in path {
            // The recipient may have moved outside the original selector footprint.
            if !read_tile(tx, authority, room, runtime, objects, position)
                .await?
                .present
            {
                return Err(SpellCastDisposition::TargetIllegal);
            }
            cues.push(LocatedCueRequest {
                binding: binding.into(),
                target: CueTarget::Tile(
                    QualifiedCueTile::from_owners(room, runtime, cell(position))
                        .map_err(|_| SpellCastDisposition::Rejected)?,
                ),
            });
        }
    }
    let source = spell
        .authored
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    if let Some(p) = &source.header.presentation
        && let Some(binding) = &p.impact_cue
    {
        cues.push(LocatedCueRequest {
            binding: binding.clone(),
            target: CueTarget::Actor(target),
        });
    }
    let selected = ability(spell, None)?;
    for reference in &selected.effects {
        let effect = source
            .dependencies
            .effects
            .iter()
            .find(|e| e.identity.key == reference.key && e.identity.revision == reference.revision)
            .ok_or(SpellCastDisposition::Rejected)?;
        if let Some(p) = &effect.presentation {
            for binding in [&p.impact_asset_binding, &p.projectile_asset_binding]
                .into_iter()
                .flatten()
            {
                cues.push(LocatedCueRequest {
                    binding: binding.clone(),
                    target: CueTarget::Actor(target),
                });
            }
        }
    }
    Ok(cues)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RuneTargets {
    paralyze: u32,
    self_target: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static RUNE_TARGETS: std::sync::LazyLock<RuneTargets> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/abilities/rune-targets.json"
    ))
    .expect("invalid rune-targets content")
});

#[test]
fn loads_rune_targets() {
    assert!(RUNE_TARGETS.paralyze != RUNE_TARGETS.self_target);
}
