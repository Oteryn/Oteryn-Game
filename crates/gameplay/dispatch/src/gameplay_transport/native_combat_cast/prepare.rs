//! Owner qualification, spatial facts, preview and live native combat phases.
use super::*;
use crate::gameplay_transport::spell_presentations::monk_bond_impact;
use crate::spell::delayed_execution::DueSpellChildren;
use crate::spell::native::CompiledNativeSpellPlanExt;
use oteryn_gameplay_spell_rules::native_actor_states::EquipmentAttackPlan;
#[cfg(test)]
use oteryn_gameplay_spell_rules::native_actor_states::EquipmentFacts;
use oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::preparation::{EquipmentCast, PaidPreparation, PreviewPhase, SpatialPhase, SpatialPlan, native_aim, plan_spatial, prepare_payment, prepare_preview, qualify_magnitude};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::preparation::{paid_combat, wheel_combat_footprint};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "aim_tests.rs"]
mod aim_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "weapon_damage_tests.rs"]
mod weapon_damage_tests;

#[allow(clippy::too_many_arguments)]
pub async fn prepare_from_owners(
    reads: &mut CastReads<'_, '_>,
    root: &crate::durability::DurabilityRoot,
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
    rune: Option<&ItemSpellCastIntent>,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    refusal_detail: &mut Option<SpellCastRefusalDetail>,
    draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<PreparedNativeCombatCast, SpellCastDisposition> {
    let Execution::NativeProfile(profile) = &spell.execution else {
        return reject();
    };
    let recipe = &profile.spell()["execution"]["native_behavior"];
    let key = recipe["key"]
        .as_str()
        .ok_or(SpellCastDisposition::Rejected)?;
    if intent.target == SpellTarget::SelfOrigin
        && !super::ordinary_combat::permits_self_origin(spell)
    {
        return reject();
    }
    let aim = native_aim(key, spell, intent)?;
    let bash = spell.key == monk_equipment::SHIELD_BASH;
    if !bash
        && aim.is_none()
        && matches!(intent.target, SpellTarget::Position(_))
        && !spell
            .authored
            .as_ref()
            .is_some_and(|p| p.header.targeting.cast_at_position == Some(true))
    {
        return reject();
    }
    if !(monk_equipment::applies(spell)
        || matches!(
            key,
            "wheel_combat"
                | "avatar_state"
                | "monster_ai_override"
                | "mass_spirit_mend"
                | "mana_shield_capacity"
                | "delayed_strike"
                | "owned_field_buff"
        ))
        || (!bash
            && key != "delayed_strike"
            && aim.is_none()
            && (intent.aim_at_target || intent.target != SpellTarget::None))
        || book.indexed(intent.spell) != Some(spell)
        || content.spell_book().indexed(intent.spell) != Some(spell)
        || !matches!(spell.carrier, crate::spell::Carrier::Instant { .. })
    {
        return reject();
    }
    let parameters = &recipe["parameters"];
    let b = owned.binding();
    let actor = b.actor;
    let session = command.game_session_id();
    let actual = runtime.binding();
    if b.session != session
        || authority.command() != command
        || authority.character_id_bytes() != b.character
        || authority.compatible_content_digest() != content.source_digest()
        || authority.runtime_scope() != actual.runtime_scope()
        || authority.scope_generation() != actual.scope_generation().get()
        || b.content_digest != runtime.content_pin().server_artifact_digest()
    {
        return reject();
    }
    let before_snapshot = states
        .get(runtime, actor, session)
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    let before = &before_snapshot;
    let cast_origin_tile = qualify_aggressive_cast_origin(
        reads,
        authority,
        room,
        runtime,
        objects,
        actor,
        before,
        spell,
        now,
        refusal_detail,
    )
    .await?;
    let party = if may_heal_player(spell)
        || matches!(
            before.source_party_vocation(),
            crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
        ) {
        Some(
            crate::gameplay_transport::party_spell_owner::cast_party_world(
                reads, root, authority, runtime, states, b.actor, b.session,
            )
            .await
            .map_err(|_| SpellCastDisposition::Rejected)?,
        )
    } else {
        None
    };
    let caster = owned
        .caster(
            before,
            spell,
            content,
            before.owned_harmony_multiplier(spell)?,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let training_formula = content
        .training_formula()
        .ok_or(SpellCastDisposition::Rejected)?;
    let equipment_facts = monk_equipment::applies(spell)
        .then(|| monk_equipment::facts(content, owned, spell, &caster, now))
        .transpose()?;
    let equipment_plan = equipment_facts
        .as_ref()
        .map(|facts| {
            let Plan::Equipment(mut plan) = profile
                .plan(Facts::Equipment(facts), &mut |minimum, _| minimum)
                .map_err(|_| SpellCastDisposition::Rejected)?
            else {
                return reject();
            };
            monk_equipment::apply_parity(spell, &caster, facts, &mut plan)?;
            Ok(plan)
        })
        .transpose()?;
    let monk_bond = if spell.key == "candidate:spell/spiritual_outburst" {
        Some(ordinary_combat::monk_weapon_element(
            content,
            owned.equipment(),
        )?)
    } else {
        None
    };
    let stage = if key == "owned_field_buff"
        || (key == "delayed_strike"
            && spell
                .authored
                .as_ref()
                .is_some_and(|p| p.header.requirements.wheel_unlock == Some(true)))
    {
        owned
            .wheel_stage(&spell.name, now.get())
            .map_err(|_| SpellCastDisposition::Rejected)?
    } else {
        match parameters.get("wheel") {
            Some(w) => owned
                .wheel_stage(
                    w["perk"].as_str().ok_or(SpellCastDisposition::Rejected)?,
                    now.get(),
                )
                .or_else(|error| {
                    wheel_stage_without_owner(w, error, owned.has_current_wheel(now.get()))
                })?,
            None => 0,
        }
    };
    let elemental = if parameters.get("elemental_stance").is_some() {
        owned
            .elemental_stance_for_cast(now.get())
            .map_err(|_| SpellCastDisposition::Rejected)?
    } else {
        ElementalStance::None
    }; // unconsumed for these recipes
    let roster = cast_roster(runtime, actor)?;
    let creatures = roster_creatures(runtime, &roster)?;
    let player_predecessors = roster_players(runtime, states, actor, &roster, &creatures);
    let SpatialPhase {
        position,
        bindings,
        mut tiles,
        operational,
        facts,
        delayed,
        equipment_geometry,
    } = prepare_spatial(
        reads,
        authority,
        runtime,
        states,
        room,
        objects,
        spell,
        intent,
        aim,
        parameters,
        equipment_plan.as_deref(),
        actor,
        stage,
        elemental,
        now,
        &caster,
        &roster,
        attack_target,
        None,
        cast_origin_tile,
        owned,
        before,
    )
    .await?;
    let carnage = super::outgoing_charms::carnage_tiles(runtime, states, actor, &roster, |at| {
        tiles.contains_key(at)
    });
    tiles.extend(
        super::outgoing_charms::read_carnage_tiles(
            reads, authority, room, runtime, objects, carnage,
        )
        .await?,
    );
    let equipment = equipment_facts
        .as_ref()
        .zip(equipment_plan.as_ref())
        .map(|(facts, plan)| {
            Ok::<_, SpellCastDisposition>(EquipmentCast {
                facts,
                plan,
                geometry: &equipment_geometry,
                damage_percent: monk_equipment::damage_percent(spell, before, owned, now)?,
            })
        })
        .transpose()?;
    let players: Vec<_> = player_predecessors
        .iter()
        .map(|(a, _, p)| (*a, p))
        .collect();
    let PreviewPhase {
        needs_magnitude,
        binding,
        attacker,
        stamp,
    } = prepare_preview(
        runtime,
        states,
        room,
        content,
        charms,
        owned,
        book,
        spell,
        intent,
        command,
        &occurrence,
        training_occurrence,
        now,
        rune,
        profile,
        before,
        &caster,
        &operational,
        &facts,
        delayed.as_ref(),
        equipment,
        monk_bond,
        &bindings,
        &players,
        training_formula,
        position,
        stage,
        refusal_detail,
    )?;
    let PaidPreparation {
        item_operations,
        paid,
        lowered,
        training,
        timers,
        magnitude,
        presentation,
    } = prepare_payment(
        runtime,
        states,
        room,
        content,
        charms,
        owned,
        book,
        spell,
        intent,
        command,
        &occurrence,
        training_occurrence,
        now,
        profile,
        before,
        &caster,
        &operational,
        &facts,
        delayed.as_ref(),
        equipment,
        monk_bond,
        &bindings,
        &players,
        training_formula,
        position,
        needs_magnitude,
        binding,
        attacker,
        stamp,
        refusal_detail,
        draw,
    )?;
    Ok(PreparedNativeCombatCast {
        shield_slam_debuff: equipment_plan.as_ref().and_then(|plan| {
            plan.components
                .iter()
                .find_map(|component| component.next_auto_attack)
        }),
        outgoing_charms: None,
        leech_inputs: Vec::new(),
        item_spell_leech: item_spell_augments::leech(
            owned,
            spell,
            before,
            now,
            item_spell_augments::world_event_leech(runtime),
        ),
        corpse_companion: None,
        direct_companion: None,
        field_policy_revision: None,
        carried_target: None,
        item_operations,
        item_creations: Vec::new(),
        party,
        before: before.clone(),
        paid: paid.next,
        batch: lowered.batch,
        tile_facts: tiles,
        roster,
        training,
        timers,
        magnitude: magnitude.map(Box::new),
        facts_binding: b.clone(),
        creatures,
        players: player_predecessors,
        equipment: owned.equipment().clone(),
        presentation: Some(presentation),
        installation: None,
    })
}

#[allow(clippy::too_many_arguments)]
async fn prepare_spatial(
    reads: &mut CastReads<'_, '_>,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    aim: Option<super::ordinary_combat::Aim>,
    parameters: &Value,
    equipment_plan: Option<&EquipmentAttackPlan>,
    actor: ExactActorRef,
    stage: u8,
    elemental: ElementalStance,
    now: SemanticTimeMicros,
    caster: &crate::spell::CasterState,
    roster: &[(
        ExactActorRef,
        MovementPositionSnapshot,
        Option<GameSessionId>,
    )],
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    saved: Option<&crate::spell::delayed_execution::SavedStrike>,
    cast_origin_tile: Option<TileFlags>,
    owned: &OwnedCastFacts,
    before: &PlayerSpellState,
) -> Result<SpatialPhase, SpellCastDisposition> {
    let SpatialPlan {
        position,
        direction_available,
        is_delayed,
        is_divine_grenade,
        is_field,
        aimed,
        held,
        bash,
        bash_held,
        facing_direction,
        origin,
        sight_origin,
        equipment_geometry,
        field_positions,
        bindings,
        attackable,
        mut targets,
        footprint,
        paths,
    } = plan_spatial(
        runtime,
        states,
        spell,
        intent,
        aim,
        parameters,
        equipment_plan,
        actor,
        stage,
        now,
        roster,
        attack_target,
        saved,
    )?;
    let caster_id = u64::from(actor.actor_local_id());
    let mut tiles = BTreeMap::new();
    for p in footprint {
        let flags = match cast_origin_tile {
            Some(flags) if p == position => flags,
            _ => cast_tile(reads, authority, room, runtime, objects, p).await?,
        };
        tiles.insert(p, flags);
    }
    let caster_tile = tiles.get(&position).ok_or(SpellCastDisposition::Rejected)?;
    if !caster_tile.present {
        return reject();
    }
    let mut clear_sight = BTreeSet::new();
    for (pair, steps) in paths {
        if steps
            .iter()
            .all(|(p, exempt)| *exempt || tiles.get(p).is_some_and(|t| !t.projectile))
        {
            clear_sight.insert(pair);
        }
    }
    for target in &mut targets {
        target.legal = tiles.get(&target.position).is_some_and(|tile| {
            cast_plans::target_legal(
                tile,
                caster_tile,
                target.health,
                spell.aggressive,
                target.kind == TargetKind::MasterlessMonster,
                attackable.contains(&target.id),
            )
        });
    }
    let bash_target = if bash {
        let target = bindings
            .iter()
            .find(|binding| {
                (!bash_held
                    || attack_target.is_some_and(|held| {
                        binding.actor.placement_identity() == held.identity
                            && binding.actor.actor_local_generation() == held.generation
                    }))
                    && targets.iter().any(|target| {
                        target.id == binding.source_id
                            && target.position == origin
                            && target.legal
                            && target.id != caster_id
                            && clear_sight.contains(&(position, origin))
                    })
            })
            .ok_or(SpellCastDisposition::TargetIllegal)?;
        Some(crate::spell::target::CastTarget {
            caster: caster_id,
            creature: target.source_id,
            actor: target.target_atom.clone(),
            master: None,
        })
    } else {
        None
    };
    let target_position = match intent.target {
        _ if bash => Some(origin),
        _ if aimed => None,
        _ if is_delayed
            && spell
                .authored
                .as_ref()
                .is_some_and(|p| p.header.targeting.cast_at_position == Some(true)) =>
        {
            Some(origin)
        }
        SpellTarget::Position(_) | SpellTarget::SelfOrigin => Some(origin),
        _ => None,
    };
    let operational = OperationalCastFacts {
        caster_position: position,
        target_position,
        target: bash_target.clone(),
        line_of_sight_clear: target_position
            .map(|p| p == position || clear_sight.contains(&(position, p))),
        direction_available,
        wheel_unlocked: (parameters.get("wheel").is_some()
            || spell
                .authored
                .as_ref()
                .is_some_and(|p| p.header.requirements.wheel_unlock == Some(true)))
        .then_some(stage > 0),
        in_protection_zone: caster_tile.protection,
        target_tile_solid: tiles.get(&origin).map(|t| t.solid),
        target_tile_creature: Some(
            targets
                .iter()
                .any(|t| t.position == origin && t.id != caster_id),
        ),
    };
    let mut facts = NativeCombatFacts {
        now_ms: now.get() / 1000,
        stage,
        inputs: FormulaInputs {
            level: caster.level,
            magic_level: caster.magic_level,
            base_power: spell.base_power,
            attack_skill: caster.attack_skill,
            attack_value: caster.attack_value,
            attack_factor: caster.attack_factor,
            shielding_skill: caster.shielding_skill,
            shield_defense: caster.shield_defense,
        },
        maximum_mana: caster.max_mana,
        caster: caster_id,
        caster_position: position,
        area_origin: origin,
        area_sight_origin: sight_origin,
        direction: facing_direction,
        explicit_target: bash_target.map(|target| target.creature),
        attacked_target: None,
        targets,
        clear_sight,
        floor_change_tiles: tiles
            .iter()
            .filter_map(|(p, t)| t.floor_change.then_some(*p))
            .collect(),
        elemental_stance: elemental,
        incoming_hit: None,
    };
    // Positional Tactics reads the same complete current spatial census as this plan.
    crate::spell::wheel_formula::WheelFormulaMagic::from_position(
        owned,
        runtime,
        before,
        now.get(),
    )
    .map_err(|_| SpellCastDisposition::Rejected)?
    .native_inputs(
        &mut facts.inputs,
        caster.melee_weapon,
        parameters["element"].as_str(),
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let delayed = if is_delayed || is_field {
        let mut delayed = delayed_strikes::facts(
            runtime,
            owned,
            before,
            caster,
            spell,
            &facts,
            &tiles,
            held.map(|(a, _)| u64::from(a.actor_local_id())),
            saved,
            is_divine_grenade,
        )?;
        delayed.field_tiles = field_positions
            .into_iter()
            .map(|position| {
                let tile = tiles.get(&position).ok_or(SpellCastDisposition::Rejected)?;
                Ok(crate::spell::native_delayed::FieldTileSnapshot {
                    position,
                    exists: tile.present,
                    immovable_block_solid: tile.solid,
                    floor_change: tile.floor_change,
                })
            })
            .collect::<Result<_, SpellCastDisposition>>()?;
        Some(delayed)
    } else {
        None
    };
    Ok(SpatialPhase {
        position,
        bindings,
        tiles,
        operational,
        facts,
        delayed,
        equipment_geometry,
    })
}

/// Due-only planning has no payment anchor and cannot consume a second resource cost.
#[allow(
    clippy::too_many_arguments,
    reason = "fresh due SQL and physical owner inputs"
)]
pub(in crate::gameplay_transport) async fn prepare_strike_due(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    owned: &OwnedCastFacts,
    book: &SpellBook,
    saved: &crate::spell::delayed_execution::SavedStrike,
    now: SemanticTimeMicros,
    talisman: &crate::durability::task_board::BountyTalismanSnapshot,
    decision: oteryn_simulation_determinism::DecisionOccurrenceId,
    draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<Option<crate::spell::delayed_execution::ResolvedStrike>, SpellCastDisposition> {
    let index = (1_u32..)
        .map_while(std::num::NonZeroU32::new)
        .take_while(|i| book.source_indexed(*i).is_some())
        .find(|i| {
            book.source_indexed(*i).is_some_and(|(s, active)| {
                active
                    && matches!(&s.execution,
            Execution::NativeProfile(p) if p.spell() == saved.binding.spell.spell())
            })
        })
        .ok_or(SpellCastDisposition::Rejected)?;
    let spell = book.indexed(index).ok_or(SpellCastDisposition::Rejected)?;
    let before = states
        .get(
            runtime,
            saved.binding.caster,
            saved.binding.command.game_session_id(),
        )
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    let caster = owned
        .numerical_caster(
            &before,
            spell,
            content,
            before.owned_harmony_multiplier(spell)?,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let parameters = &saved.binding.spell.spell()["execution"]["native_behavior"]["parameters"];
    let stage = if spell
        .authored
        .as_ref()
        .is_some_and(|p| p.header.requirements.wheel_unlock == Some(true))
    {
        owned
            .wheel_stage(&spell.name, now.get())
            .map_err(|_| SpellCastDisposition::Rejected)?
    } else {
        0
    };
    // As in `plan_spatial`: a due area hits where it was placed, a due chain starts at the caster.
    let roster = if parameters.get("chain").is_none() {
        let at = saved.scheduled.position;
        cast_roster_at(
            runtime,
            MovementLocalPosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            },
        )?
    } else {
        cast_roster(runtime, saved.binding.caster)?
    };
    let intent = SpellCastIntent {
        spell: index,
        target: SpellTarget::None,
        aim_at_target: false,
    };
    let spatial = prepare_spatial(
        &mut CastReads::Stored(tx),
        authority,
        runtime,
        states,
        room,
        objects,
        spell,
        &intent,
        None,
        parameters,
        None,
        saved.binding.caster,
        stage,
        ElementalStance::None,
        now,
        &caster,
        &roster,
        None,
        Some(saved),
        None,
        owned,
        &before,
    )
    .await?;
    let facts = spatial
        .delayed
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    // A current planner refusal retires the pending strike. A valid empty area
    // remains a real Combat: Crystal combat.cpp:1525-1527 consumes Focus before
    // enumerating victims, and its presentation/receipt still belong to this due.
    let Ok(Plan::Delayed(plan)) = saved.binding.spell.plan(Facts::Delayed(facts), draw) else {
        return Ok(None);
    };
    let crate::spell::native_delayed::NativeDelayedPlan::Occurrence { strike, .. } = plan.as_ref()
    else {
        return reject();
    };
    let Some(strike) = strike.as_ref() else {
        return Ok(None);
    };
    let plan = delayed_strikes::combat(Some(strike), None, saved.monk_bond);
    let players: Vec<_> = states
        .actors
        .iter()
        .filter(|(a, s, _)| states.get(runtime, *a, *s).is_some())
        .map(|(a, _, state)| (*a, state))
        .collect();
    let mut magnitude = qualify_magnitude(
        runtime,
        &before,
        owned,
        (
            saved.binding.caster,
            saved.binding.command.game_session_id(),
        ),
        spell,
        content,
        &plan,
        &spatial.bindings,
        &players,
        now.get() / 1000,
    )?;
    magnitude
        .bind_native_health_observations(runtime, owned.native_health_observations())
        .map_err(|_| SpellCastDisposition::Rejected)?;
    magnitude
        .select_item_spell(spell)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    if !strike.suppress_charms {
        crate::gameplay_transport::attack::charm_combat::select_spell_critical(
            states,
            runtime,
            charms,
            saved.binding.caster,
            saved.binding.command,
            &mut magnitude,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    }
    if strike.modifier_timing
        == crate::spell::native_delayed::ModifierTiming::CastBuffsAndOccurrenceModifiers
    {
        magnitude
            .select_planted_strike(&saved.cast_modifiers)
            .map_err(|_| SpellCastDisposition::Rejected)?;
    }
    if let Some(stance) = &saved.scheduled.stance {
        magnitude
            .select_echo_stance(stance)
            .map_err(|_| SpellCastDisposition::Rejected)?;
    }
    let mut binding: Value = serde_json::from_slice(&saved.binding.parent_binding)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let object = binding
        .as_object_mut()
        .ok_or(SpellCastDisposition::Rejected)?;
    object.remove("source_presentation_bytes");
    object.insert("delayed_strike_due".into(), json!(true));
    let batch = OwnerCombatBatch {
        caster: saved.binding.caster,
        attacker: saved.binding.attacker,
        current_lease_generation: owned.binding().lease_generation,
        command: saved.binding.command,
        occurrence: saved.binding.occurrence.clone().into(),
        binding: serde_json::to_vec(&binding).map_err(|_| SpellCastDisposition::Rejected)?,
        anchor: None,
        now_us: Some(now),
        now_ms: now.get() / 1000,
        effects: Vec::new(),
        deferred: None,
    };
    let mut lowered = lower_native(
        runtime,
        batch,
        u64::from(saved.binding.caster.actor_local_id()),
        &plan,
        &spatial.bindings,
        saved.first_sub_ordinal,
        &mut |plan, hit, target| magnitude.finish_with_damage_healing(plan, hit, target, draw),
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let mut leech = item_spell_augments::leech_projection::capture(
        runtime,
        states,
        charms,
        &lowered.batch,
        item_spell_augments::leech(
            owned,
            spell,
            &before,
            now,
            item_spell_augments::world_event_leech(runtime),
        ),
        Some(&magnitude),
        &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(content.source_digest()),
        decision,
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let (candidates, children) = if strike.suppress_charms {
        (
            Vec::new(),
            std::sync::OnceLock::from(DueSpellChildren::default()),
        )
    } else {
        (
            super::outgoing_charms::due_candidates(
                tx,
                authority,
                runtime,
                room,
                objects,
                &lowered.batch,
            )
            .await?,
            std::sync::OnceLock::new(),
        )
    };
    let bounty_leech =
        crate::gameplay_transport::task_board::bounty_talisman::apply_spell_bonuses_with_leech(
            runtime,
            &mut lowered.batch,
            talisman,
            &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                content.source_digest(),
            ),
            decision,
            &mut leech,
            (states, Some(&mut magnitude)),
        )
        .ok_or(SpellCastDisposition::Rejected)?;
    let cues = delayed_strikes::strike_cues(
        room,
        runtime,
        Some(strike),
        &spatial.bindings,
        saved
            .monk_bond
            .and_then(|element| monk_bond_impact(spell, element)),
    )?;
    let presentation = states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .prepare_positions(
            runtime,
            content,
            index,
            &saved.binding.spell,
            &mut lowered.batch,
            cues,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .hold_prepared_before_sql(runtime, &presentation, &lowered.batch)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    Ok(Some(crate::spell::delayed_execution::ResolvedStrike {
        augments: crate::spell::delayed_execution::DueSpellAugments {
            leech,
            candidates,
            talisman: talisman.clone(),
            children: children.into(),
        },
        batch: lowered.batch,
        bounty_leech,
        presentation: std::sync::Arc::new(presentation),
        magnitude: std::sync::Arc::new(magnitude),
        owned: owned.clone(),
    }))
}
