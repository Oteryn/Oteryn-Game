//! Source, spatial, legality and payment phases of ordinary cast preparation.
use super::*;

#[path = "prepare/targets.rs"]
mod targets;
use targets::qualify_targets;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::{PaidPreparation, SpatialPhase, SpatialPlan, TargetPhase, plan_spatial, prepare_payment};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::cursor_point;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::{Aim, aim, aim_point, aimed_origin, planned_reads};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "aim_tests.rs"]
mod aim_tests;

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_inner(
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
    legacy: Option<&crate::gameplay_transport::rune_use_bridge::LegacyRuneUse>,
    named: Option<(
        ExactActorRef,
        &oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent,
    )>,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    pvp: SpellPvp<'_>,
    protection: &mut SpellProtection,
    refusal_detail: &mut Option<oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail>,
    draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<PreparedNativeCombatCast, SpellCastDisposition> {
    let root = owner.root;
    if !applicable(spell)
        || (intent.target == SpellTarget::SelfOrigin && !permits_self_origin(spell))
        || book.indexed(intent.spell) != Some(spell)
        || content.spell_book().indexed(intent.spell) != Some(spell)
        || (matches!(spell.carrier, crate::spell::Carrier::Rune { .. }) && rune.is_none())
    {
        return reject();
    }
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=bindings");
    let b = owned.binding();
    let actual = runtime.binding();
    if b.session != command.game_session_id()
        || authority.command() != command
        || authority.character_id_bytes() != b.character
        || authority.compatible_content_digest() != content.source_digest()
        || b.content_digest != runtime.content_pin().server_artifact_digest()
        || authority.runtime_scope() != actual.runtime_scope()
        || authority.scope_generation() != actual.scope_generation().get()
    {
        return reject();
    }
    let actor = b.actor;
    let session = b.session;
    let before = states
        .get(runtime, actor, session)
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    // CONDITIONS-0 §3.5: the gate families answer before the reentry and target checks.
    crate::spell::cast::admit_condition_gates(&before, spell, now)?;
    let source_protected = runtime
        .current_player_reentry_protection(actor, session, now.get())
        .map_err(|_| SpellCastDisposition::Rejected)?;
    if spell.aggressive && source_protected {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let cast_origin_tile = qualify_aggressive_cast_origin(
        reads,
        authority,
        room,
        runtime,
        objects,
        actor,
        &before,
        spell,
        now,
        refusal_detail,
    )
    .await?;
    let caster = owned
        .caster_for_admission(
            &before,
            spell,
            content,
            before.owned_harmony_multiplier(spell)?,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=caster_qualified");
    let profile = spell
        .authored
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    let aim = aim(spell, intent)?;
    // An aimed wave or beam qualifies its targets as a facing cast does.
    let targeted = if aim.is_some() {
        SpellCastIntent {
            target: SpellTarget::None,
            aim_at_target: false,
            ..*intent
        }
    } else {
        *intent
    };
    let party = if matches!(spell.execution, Execution::PartyBuff(_))
        || may_heal_player(spell)
        || matches!(
            before.source_party_vocation(),
            crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
        ) {
        Some(
            crate::gameplay_transport::party_spell_owner::cast_party_world(
                reads, root, authority, runtime, states, actor, session,
            )
            .await
            .map_err(|_| SpellCastDisposition::Rejected)?,
        )
    } else {
        None
    };
    let roster = cast_roster(runtime, actor)?;
    let creatures = roster_creatures(runtime, &roster)?;
    let players = roster_players(runtime, states, actor, &roster, &creatures);
    let spatial = prepare_spatial(
        reads,
        authority,
        runtime,
        room,
        objects,
        spell,
        intent,
        aim,
        profile,
        actor,
        attack_target,
        &roster,
        &creatures,
        states,
        now,
        cast_origin_tile,
    )
    .await?;
    let carnage = outgoing_charms::carnage_tiles(runtime, states, actor, &roster, |at| {
        spatial.tiles.contains_key(at)
    });
    let carnage =
        outgoing_charms::read_carnage_tiles(reads, authority, room, runtime, objects, carnage)
            .await?;
    let caster_position = spatial.caster_position;
    let TargetPhase {
        mut world,
        operational,
        pvp_targets,
        equipment,
        chain_start,
        bindings,
    } = qualify_targets(
        reads, owner, authority, runtime, states, room, objects, spell, &targeted, profile, actor,
        named, pvp, &players, &creatures, spatial, now,
    )
    .await?;
    let PaidPreparation {
        paid,
        output,
        training,
        timers,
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
        rune,
        legacy,
        named,
        &before,
        &caster,
        &party,
        &bindings,
        &world,
        &operational,
        &pvp_targets,
        &equipment,
        chain_start,
        caster_position,
        refusal_detail,
        draw,
    )?;
    *protection = SpellProtection {
        equipment,
        spends: output.charge_spends,
    };
    world.tiles.extend(carnage);
    Ok(PreparedNativeCombatCast {
        shield_slam_debuff: None,
        outgoing_charms: None,
        leech_inputs: Vec::new(),
        item_spell_leech: item_spell_augments::leech(
            owned,
            spell,
            &before,
            now,
            item_spell_augments::world_event_leech(runtime),
        ),
        corpse_companion: None,
        direct_companion: None,
        field_policy_revision: None,
        carried_target: None,
        item_operations: Vec::new(),
        party,
        before,
        paid,
        batch: output.batch,
        tile_facts: world.tiles,
        roster,
        training,
        timers,
        magnitude: output.magnitude.map(Box::new),
        facts_binding: b.clone(),
        creatures,
        players,
        equipment: owned.equipment().clone(),
        presentation: Some(output.presentation),
        installation: None,
        item_creations: output.items,
    })
}

#[allow(clippy::too_many_arguments)]
async fn prepare_spatial(
    reads: &mut CastReads<'_, '_>,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    aim: Option<Aim>,
    profile: &crate::spell::executable_catalog::OperationalProfile,
    actor: ExactActorRef,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    roster: &[(
        ExactActorRef,
        MovementPositionSnapshot,
        Option<GameSessionId>,
    )],
    creatures: &[crate::foundation::CompanionSnapshot],
    states: &ChannelSpellStates,
    now: SemanticTimeMicros,
    cast_origin_tile: Option<TileFlags>,
) -> Result<SpatialPhase, SpellCastDisposition> {
    let SpatialPlan {
        direction_available,
        caster_position,
        origin,
        facing,
        bindings,
        chain_creatures,
        sight_origin,
        footprint,
        hit_tiles,
        paths,
        attack_target_actor,
        attack_target_tile,
    } = plan_spatial(
        runtime,
        spell,
        intent,
        aim,
        profile,
        actor,
        attack_target,
        roster,
        creatures,
        states,
        now,
    )?;
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=tile_reads");
    let mut tiles = BTreeMap::new();
    for p in footprint {
        let flags = match cast_origin_tile {
            Some(flags) if p == caster_position => flags,
            _ => cast_tile(reads, authority, room, runtime, objects, p).await?,
        };
        tiles.insert(p, flags);
    }
    let caster_tile = tiles
        .get(&caster_position)
        .ok_or(SpellCastDisposition::Rejected)?;
    if !caster_tile.present {
        return reject();
    }
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=tiles_qualified");
    let caster_protection = caster_tile.protection;
    let sight = paths
        .into_iter()
        .filter_map(|(pair, steps)| {
            steps
                .iter()
                .all(|(p, exempt)| *exempt || tiles.get(p).is_some_and(|t| !t.projectile))
                .then_some(pair)
        })
        .collect::<BTreeSet<_>>();
    Ok(SpatialPhase {
        direction_available,
        caster_position,
        origin,
        facing,
        bindings,
        chain_creatures,
        sight_origin,
        tiles,
        hit_tiles,
        sight,
        attack_target_actor,
        attack_target_tile,
        caster_protection,
    })
}
