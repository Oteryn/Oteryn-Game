//! Source, spatial, legality and payment phases of ordinary cast preparation.
use super::*;
use oteryn_gameplay_spell_rules::dispatch_plans::cast_legality::reach_refusal;

struct SpatialPhase {
    direction_available: bool,
    caster_position: TilePosition,
    origin: TilePosition,
    facing: Direction,
    bindings: Vec<LiveActorBinding>,
    chain_creatures: Vec<ChainCreature>,
    sight_origin: TilePosition,
    tiles: BTreeMap<TilePosition, TileFlags>,
    sight: BTreeSet<(TilePosition, TilePosition)>,
    attack_target_actor: Option<ExactActorRef>,
    attack_target_tile: Option<TilePosition>,
    caster_protection: bool,
}

/// WU26-14 (Winter Update 2026 test server): what `aim_at_target` with `NONE` or `POSITION` asks
/// of a wave or beam spell, the old form of the `aim_mode` options TARGET and CURSOR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum Aim {
    /// Towards the held attack target, or the facing without one.
    Target,
    /// Towards the tile under the cursor.
    Cursor(TilePosition),
}

/// WU26-14: the target option of `intent`. A wave or beam (`needs_direction`) honours TARGET and
/// CURSOR; a strike (`target_or_direction`) keeps the SPELL-D7 behaviour; any other spell refuses
/// them. `ATTACK_TARGET` and casts without `aim_at_target` are unchanged.
pub(in crate::gameplay_transport) fn aim(
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
) -> Result<Option<Aim>, SpellCastDisposition> {
    let aim = match (intent.target, intent.aim_at_target) {
        (SpellTarget::None, true) => Aim::Target,
        (SpellTarget::Position(p), true) => Aim::Cursor(TilePosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        }),
        _ => return Ok(None),
    };
    if spell
        .authored
        .as_ref()
        .is_some_and(|p| p.header.targeting.needs_direction)
    {
        Ok(Some(aim))
    } else if spell.target_or_direction {
        Ok(None)
    } else {
        reject()
    }
}

/// WU26-14: the geometry origin and facing of a wave or beam aimed at `point`. The direction is
/// the cardinal one towards it (east and west win a tie), else the caster's facing; the origin is
/// the tile next to the caster. The character's own facing is not changed.
pub(in crate::gameplay_transport) fn aimed_origin(
    caster: TilePosition,
    facing: Option<Direction>,
    point: Option<TilePosition>,
) -> Result<(TilePosition, Direction), SpellCastDisposition> {
    let aim = point.and_then(|p| plans::aimed_cardinal(plan_position(caster), plan_position(p)));
    let d = cast_direction(plans::player_spell_direction(aim, facing.map(delta)));
    let (dx, dy) = delta(d);
    Ok((offset(caster, dx, dy)?, d))
}

/// WU26-14: the tile an aimed cast turns toward. TARGET is the held target the caster sees;
/// CURSOR is the cursor tile while it lies in the caster's view on its floor. Outside the view on
/// the caster's floor, as without a seen target, there is none and the cast keeps the facing.
pub(in crate::gameplay_transport) fn aim_point(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    caster: MovementLocalPosition,
    aim: Aim,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    now: SemanticTimeMicros,
) -> Result<Option<TilePosition>, SpellCastDisposition> {
    match aim {
        Aim::Target => Ok(aimed_target_tile(
            runtime,
            states,
            actor,
            caster,
            attack_target,
            now,
        )),
        Aim::Cursor(p) => cursor_point(caster, p),
    }
}

/// WU26-14 CURSOR: a cursor tile on another floor is `TargetIllegal` (`actor_spell_v1.proto`,
/// `SPELL_AIM_MODE_CURSOR`); one outside the caster's view on its floor gives no tile.
fn cursor_point(
    caster: MovementLocalPosition,
    p: TilePosition,
) -> Result<Option<TilePosition>, SpellCastDisposition> {
    if p.floor != caster.floor {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    Ok(in_view(caster, p).then_some(p))
}

/// WU26-14: `p` is on the caster's floor and inside its view.
fn in_view(caster: MovementLocalPosition, p: TilePosition) -> bool {
    p.floor == caster.floor
        && crate::gameplay_transport::attack::sees(
            caster,
            MovementLocalPosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            },
        )
}

/// WU26-14 TARGET: the tile of the held attack target while it is a visible creature or player the
/// caster sees on its floor and that is not hidden from it; otherwise none, so the cast keeps the
/// facing.
fn aimed_target_tile(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    caster: MovementLocalPosition,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    now: SemanticTimeMicros,
) -> Option<TilePosition> {
    let held = attack_target?;
    let visible = runtime.visible_entities();
    let target = visible
        .creatures
        .iter()
        .find(|c| c.actor.placement_identity() == held.identity && c.generation == held.generation)
        .map(|c| c.actor)
        .or_else(|| {
            visible
                .players
                .iter()
                .find(|p| {
                    p.actor.placement_identity() == held.identity && p.generation == held.generation
                })
                .map(|p| p.actor)
        })?;
    if target == actor || states.player_hidden_from(runtime, actor, target, now) {
        return None;
    }
    let seen = runtime.read_actor_position(target).ok()?.position();
    (seen.floor == caster.floor && crate::gameplay_transport::attack::sees(caster, seen))
        .then(|| tile(seen))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "aim_tests.rs"]
mod aim_tests;

struct TargetPhase {
    world: World<Direction>,
    operational: OperationalCastFacts,
    pvp_targets: Vec<(ExactActorRef, bool)>,
    equipment: Vec<SpellTargetEquipment>,
    chain_start: ChainStart,
    bindings: Vec<LiveActorBinding>,
}

struct PaidPreparation {
    paid: PlayerSpellState,
    output: Output,
    training: PreparedPlayerTraining,
    timers: Option<ValidatedTimerInstall>,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_inner(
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
    rune: Option<&oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent>,
    legacy: Option<&crate::gameplay_transport::rune_use_bridge::LegacyRuneUse>,
    named: Option<(
        ExactActorRef,
        &oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent,
    )>,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    pvp_modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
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
        tx,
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
        .caster(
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
            crate::gameplay_transport::party_spell_owner::read_source_party_world_in_transaction(
                tx, root, authority, runtime, states, actor, session,
            )
            .await
            .map_err(|_| SpellCastDisposition::Rejected)?,
        )
    } else {
        None
    };
    let roster = runtime
        .positioned_actor_census()
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let creatures = roster
        .iter()
        .filter(|(_, _, s)| s.is_none())
        .map(|(a, _, _)| {
            runtime
                .companion_snapshot(*a)
                .map_err(|_| SpellCastDisposition::Rejected)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let players = states
        .actors
        .iter()
        .filter(|(a, s, _)| states.get(runtime, *a, *s).is_some())
        .cloned()
        .collect::<Vec<_>>();
    let spatial = prepare_spatial(
        tx,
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
    let caster_position = spatial.caster_position;
    let TargetPhase {
        world,
        operational,
        pvp_targets,
        equipment,
        chain_start,
        bindings,
    } = qualify_targets(
        tx, owner, authority, runtime, states, room, objects, spell, &targeted, profile, actor,
        named, pvp_modes, &players, &creatures, spatial, now,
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
    tx: &mut Transaction<'_, Postgres>,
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
    let position = runtime
        .read_actor_position(actor)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let caster_position = tile(position.position());
    // Crystal spells.cpp:1158–1206 resolves the held creature before placing the
    // area of a target-required instant spell. Legacy position requests still
    // resolve the held creature when the catalogue advertises held-target casts.
    let target = if held_target_profile(spell)
        && aim.is_none()
        && matches!(intent.target, SpellTarget::Position(_))
    {
        SpellTarget::AttackTarget
    } else {
        intent.target
    };
    // SPELL-TARGET-1: the held ATTACK-0 §4 target. No target is `TargetRequired`; one that is no
    // longer a visible creature is `TargetIllegal`.
    let attack_target_actor = match target {
        SpellTarget::AttackTarget => {
            let held = attack_target.ok_or(SpellCastDisposition::TargetRequired)?;
            Some(
                resolve_attack_target(
                    runtime,
                    states,
                    spell,
                    actor,
                    position.position(),
                    held,
                    now,
                )
                .filter(|(_, tile)| tile.floor == caster_position.floor)
                .ok_or(SpellCastDisposition::TargetIllegal)?,
            )
        }
        _ => None,
    };
    let attack_target_tile = attack_target_actor.map(|(_, t)| t);
    let attack_target_actor = attack_target_actor.map(|(a, _)| a);
    // WU26-14: an aimed wave or beam picks only its direction.
    let aimed = match aim {
        Some(aim) => Some(aimed_origin(
            caster_position,
            position.facing().map(direction),
            aim_point(
                runtime,
                states,
                actor,
                position.position(),
                aim,
                attack_target,
                now,
            )?,
        )?),
        None => None,
    };
    // A directional or aimed spell keeps the caster as geometry origin; the target only picks
    // the facing (`aim_at_target`). A single-target spell is centred on the target.
    let directional = profile.header.targeting.needs_direction || spell.target_or_direction;
    let origin = match (aimed, target) {
        (Some((origin, _)), _) => origin,
        (None, SpellTarget::Position(p)) => TilePosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        },
        (None, SpellTarget::None)
            if profile.header.targeting.needs_direction || spell.target_or_direction =>
        {
            let d = position
                .facing()
                .map(direction)
                .unwrap_or(cast_direction(plans::DEFAULT_PLAYER_SPELL_DIRECTION));
            let (dx, dy) = delta(d);
            offset(caster_position, dx, dy)?
        }
        (None, SpellTarget::None | SpellTarget::SelfOrigin) => caster_position,
        (None, SpellTarget::AttackTarget) => {
            let target = attack_target_tile.ok_or(SpellCastDisposition::TargetRequired)?;
            attack_target_origin(caster_position, target, directional)?.0
        }
    };
    if origin.floor != caster_position.floor {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let facing = if let Some((_, d)) = aimed {
        Some(d)
    } else if let Some(target) = attack_target_tile {
        attack_target_origin(caster_position, target, directional)?.1
    } else if intent.aim_at_target && origin != caster_position {
        Some(facing_to(caster_position, origin))
    } else {
        position.facing().map(direction)
    };
    let direction_available = directional || position.facing().is_some() || aimed.is_some();
    let facing = facing.unwrap_or(if directional {
        cast_direction(plans::DEFAULT_PLAYER_SPELL_DIRECTION)
    } else {
        Direction::North
    });
    let mut candidates = BTreeSet::from([caster_position, origin]);
    for a in &profile.dependencies.abilities {
        candidates.extend(geometry(a, origin, facing)?);
    }
    // A non-chain rune only acts on its authored footprint. An unrelated
    // creature's tile and sight path cannot qualify or veto this cast.
    let rune_footprint =
        matches!(spell.carrier, crate::spell::Carrier::Rune { .. }) && spell.chain.is_none();
    // A direct cast with no held target can fall back to an occupant of the
    // caster's front tile, including when its explicit position has no target.
    let fallback_front = (spell.target_or_direction
        && !spell.self_target
        && attack_target_actor.is_none()
        && profile
            .dependencies
            .abilities
            .iter()
            .any(|ability| ability.area.is_none()))
    .then(|| caster_front(caster_position, position.facing()))
    .transpose()?;
    let mut bindings = Vec::new();
    let mut chain_creatures = Vec::new();
    let mut chain_tiles = BTreeSet::new();
    for (a, p, _) in roster {
        let p = tile(p.position());
        if p.floor != caster_position.floor
            || p.x.abs_diff(caster_position.x) > MAX_SIGHT_DISTANCE
            || p.y.abs_diff(caster_position.y) > MAX_SIGHT_DISTANCE
            || (rune_footprint && !candidates.contains(&p) && attack_target_tile != Some(p))
        {
            continue;
        }
        let atom = if runtime.contains_live_creature(*a) {
            runtime
                .creature_spell_target_atom(*a)
                .map_err(|_| SpellCastDisposition::Rejected)?
        } else {
            crate::spell::combat_execution::actor_atom(*a)
        };
        let id = u64::from(a.actor_local_id());
        bindings.push(LiveActorBinding {
            source_id: id,
            actor: *a,
            target_atom: atom.clone(),
        });
        chain_creatures.push(ChainCreature {
            id,
            actor: atom,
            position: p,
        });
        plans::add_chain_search_tiles(&mut chain_tiles, plan_position(p), spell.chain.is_some())
            .map_err(|_| SpellCastDisposition::Rejected)?;
        if Some(p) == fallback_front {
            candidates.insert(p);
        }
    }
    candidates.extend(chain_tiles.into_iter().map(cast_position));
    if bindings.len() > crate::spell::combat_batch::MAX_EFFECTS {
        return reject();
    }
    let mut paths = BTreeMap::new();
    let sight_origin = if profile.header.targeting.needs_direction {
        caster_position
    } else {
        origin
    };
    for p in candidates.clone() {
        paths.insert((sight_origin, p), sight_steps(sight_origin, p)?);
    }
    paths.insert(
        (caster_position, origin),
        sight_steps(caster_position, origin)?,
    );
    if let Some(target) = attack_target_tile {
        paths.insert(
            (caster_position, target),
            sight_steps(caster_position, target)?,
        );
        candidates.insert(target);
    }
    let mut visual_tiles = BTreeSet::new();
    let explicit_chain_target = match intent.target {
        SpellTarget::AttackTarget => attack_target_tile,
        SpellTarget::Position(_) => Some(origin),
        _ => None,
    }
    .filter(|_| spell.takes_target());
    if let Some(chain) = spell
        .chain
        .as_ref()
        .filter(|_| spell.chains(explicit_chain_target.is_some()))
    {
        // Aggressive chains use the same creature admission as the target phase.
        let eligible = creatures
            .iter()
            .filter(|c| c.health > 0 && c.state.master.is_none() && c.state.policy.flags.attackable)
            .map(|c| u64::from(c.actor.actor_local_id()))
            .collect::<BTreeSet<_>>();
        let caster_id = u64::from(actor.actor_local_id());
        let possible = chain_creatures
            .iter()
            .filter(|c| c.id != caster_id && (!spell.aggressive || eligible.contains(&c.id)))
            .map(|c| plan_position(c.position))
            .collect();
        let explicit = explicit_chain_target.map(|p| {
            (
                plan_position(p),
                spell.range_tiles.unwrap_or(chain.initial_range_tiles),
            )
        });
        let search = plans::ordinary_chain_search(
            Some(chain),
            plan_position(caster_position),
            explicit,
            possible,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
        candidates.extend(search.tiles.into_iter().map(cast_position));
        visual_tiles.extend(search.visual_tiles.into_iter().map(cast_position));
        for (from, to) in search.sight {
            let (from, to) = (cast_position(from), cast_position(to));
            paths.insert((from, to), sight_steps(from, to)?);
        }
    }
    for steps in paths.values() {
        candidates.extend(steps.iter().map(|(p, _)| *p));
    }
    visual_tiles.retain(|position| !candidates.contains(position));
    if candidates.len() + visual_tiles.len() > MAX_WORLD_TILES {
        return reject();
    }
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=tile_reads");
    let mut tiles = BTreeMap::new();
    for p in candidates {
        let flags = match cast_origin_tile {
            Some(flags) if p == caster_position => flags,
            _ => read_tile(tx, authority, room, runtime, objects, p).await?,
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
        sight,
        attack_target_actor,
        attack_target_tile,
        caster_protection,
    })
}

#[allow(clippy::too_many_arguments)]
async fn qualify_targets(
    tx: &mut Transaction<'_, Postgres>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    profile: &crate::spell::executable_catalog::OperationalProfile,
    actor: ExactActorRef,
    named: Option<(ExactActorRef, &ParameterSpellCastIntent)>,
    pvp_modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    players: &[(ExactActorRef, GameSessionId, PlayerSpellState)],
    creatures: &[crate::foundation::CompanionSnapshot],
    spatial: SpatialPhase,
    now: SemanticTimeMicros,
) -> Result<TargetPhase, SpellCastDisposition> {
    let SpatialPhase {
        direction_available,
        caster_position,
        origin,
        facing,
        bindings,
        chain_creatures,
        sight_origin,
        tiles,
        sight,
        attack_target_actor,
        attack_target_tile,
        caster_protection,
    } = spatial;
    let mut pvp_targets = Vec::new();
    let mut equipment = Vec::new();
    // Direct damage and the single-target paralyze rune share the real PvP legality owner.
    let basic_pvp = spell.aggressive
        && spell.chain.is_none()
        && profile.dependencies.effects.iter().all(|e| {
            e.operation == "damage"
                || (matches!(
                    spell.carrier,
                    crate::spell::Carrier::Rune { item: 3165, .. }
                ) && e.operation == "condition"
                    && e.condition.as_ref().is_some_and(|c| c.kind == "paralyze"))
        })
        && profile
            .dependencies
            .abilities
            .iter()
            .all(|a| a.chain.is_none());
    if basic_pvp {
        for (target, session, _) in players {
            if *target == actor {
                continue;
            }
            if let Ok(facts) = crate::gameplay_transport::pvp_live::legal_player(
                tx, owner.root, authority, runtime, states, room, objects, actor, *target,
                pvp_modes,
            )
            .await
            {
                if profile
                    .dependencies
                    .effects
                    .iter()
                    .any(|effect| effect.operation == "damage")
                    && let Some(gear) = owner
                        .capture_spell_equipment(
                            tx,
                            &facts,
                            *target,
                            *session,
                            runtime.content_pin().server_artifact_digest(),
                        )
                        .await?
                {
                    equipment.push(gear);
                }
                pvp_targets.push((*target, facts.target_black));
            }
        }
    }
    let mut legal_summons = BTreeSet::new();
    // Use the ordinary PvP spell lane. Delayed chain hits have a separate owner.
    if basic_pvp {
        let summon_candidates: Vec<_> = chain_creatures
            .iter()
            .filter_map(|candidate| {
                let summon = creatures
                    .iter()
                    .find(|summon| u64::from(summon.actor.actor_local_id()) == candidate.id)?;
                let master = summon.state.master?;
                let summon_tile = tiles.get(&candidate.position)?;
                let (_, _, owner) = players.iter().find(|(player, session, _)| {
                    *player == master.actor && *session == master.session
                })?;
                (master.actor != actor
                    && summon.health > 0
                    && summon.state.policy.flags.attackable
                    && owner.vitals().health > 0
                    && !states.is_dead(master.actor)
                    && !runtime
                        .actor_staff_visibility(master.actor)
                        .is_ok_and(|f| f.0)
                    && !runtime.is_tibiadrome(master.actor)
                    && summon_tile.present
                    && !summon_tile.floor_change
                    && !summon_tile.solid
                    && !summon_tile.protection)
                    .then_some((
                        candidate.id,
                        summon.position,
                        master,
                        owner.character_facts().level,
                    ))
            })
            .collect();
        if !caster_protection
            && !runtime.is_tibiadrome(actor)
            && !runtime.actor_staff_visibility(actor).is_ok_and(|f| f.0)
            && !summon_candidates.is_empty()
        {
            use crate::durability::pvp_live::read_live_pvp_in_transaction;
            use crate::spell::world_execution::qualified_combat_tile_in_transaction;
            use oteryn_gameplay_combat_rules::pvp::{PvpActor, PvpTarget};

            let source_tile = qualified_combat_tile_in_transaction(
                tx,
                authority,
                room,
                runtime,
                objects,
                runtime
                    .read_actor_position(actor)
                    .map_err(|_| SpellCastDisposition::TargetIllegal)?
                    .position(),
            )
            .await
            .map_err(|_| SpellCastDisposition::TargetIllegal)?;
            let source = states
                .get(runtime, actor, authority.game_session_id())
                .ok_or(SpellCastDisposition::TargetIllegal)?;
            let source_tile = (source_tile.protection_zone(), source_tile.no_pvp_zone());
            for (summon_id, summon_position, master, level) in summon_candidates {
                let Ok(facts) = read_live_pvp_in_transaction(
                    tx,
                    owner.root,
                    authority,
                    runtime,
                    actor,
                    master.actor,
                    master.session,
                )
                .await
                else {
                    continue;
                };
                let Ok(target_tile) = qualified_combat_tile_in_transaction(
                    tx,
                    authority,
                    room,
                    runtime,
                    objects,
                    summon_position,
                )
                .await
                else {
                    continue;
                };
                let attacker = PvpActor {
                    level: source.character_facts().level,
                    in_protection_zone: source_tile.0,
                    on_no_pvp_tile: source_tile.1,
                    post_login_immune: facts.post_login_immune,
                    black_skull: facts.actor_black,
                    secure_mode: pvp_modes.modes.secure,
                    expert_mode: crate::gameplay_transport::pvp_expert::effective_mode(
                        pvp_modes.expert,
                        facts.actor_black,
                    ),
                };
                let owner = PvpTarget {
                    level,
                    in_protection_zone: target_tile.protection_zone(),
                    on_no_pvp_tile: target_tile.no_pvp_zone(),
                    marked: facts.marked,
                };
                if oteryn_gameplay_spell_rules::ordinary_combat::summon_owner_allows_hit(
                    facts.world,
                    &attacker,
                    &owner,
                    &facts.relation,
                ) {
                    legal_summons.insert(summon_id);
                }
            }
        }
    }
    let legal = chain_creatures
        .iter()
        .filter(|c| {
            let Some(t) = tiles.get(&c.position) else {
                return false;
            };
            if !t.present || t.floor_change || t.solid {
                return false;
            }
            if spell.aggressive {
                creatures
                    .iter()
                    .find(|m| u64::from(m.actor.actor_local_id()) == c.id)
                    .is_some_and(|m| {
                        m.health > 0
                            && m.state.master.is_none()
                            && m.state.policy.flags.attackable
                            && !t.protection
                            && !caster_protection
                    })
                    || legal_summons.contains(&c.id)
                    || pvp_targets
                        .iter()
                        .any(|(a, _)| u64::from(a.actor_local_id()) == c.id)
            } else {
                true
            }
        })
        .map(|c| c.id)
        .collect::<BTreeSet<_>>();
    let selected = if matches!(
        intent.target,
        SpellTarget::Position(_) | SpellTarget::AttackTarget
    ) {
        chain_creatures
            .iter()
            .filter(|c| {
                attack_target_actor.is_none_or(|t| u64::from(t.actor_local_id()) == c.id)
                    && c.position == attack_target_tile.unwrap_or(origin)
                    && legal.contains(&c.id)
                    && named.is_none_or(|(a, _)| u64::from(a.actor_local_id()) == c.id)
            })
            .min_by_key(|c| c.id)
    } else {
        None
    };
    let selected_actor = selected.and_then(|c| bindings.iter().find(|b| b.source_id == c.id));
    // A position or player name cannot bypass direct-target visibility. Untargeted
    // area effects still resolve their tiles, including unseen occupants.
    if (profile.header.targeting.needs_target
        || named.is_some()
        || intent.target == SpellTarget::AttackTarget)
        && selected_actor
            .is_some_and(|target| states.player_hidden_from(runtime, actor, target.actor, now))
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    if let Some(target) = attack_target_tile
        && (selected_actor.is_none()
            || !(caster_position == target || sight.contains(&(caster_position, target)))
            || reach_refusal(
                profile,
                (caster_position.x, caster_position.y, caster_position.floor),
                (target.x, target.y, target.floor),
            )
            .is_some())
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    if named.is_some_and(|(a, _)| selected_actor.is_none_or(|b| b.actor != a)) {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    if selected_actor.is_some_and(|t| t.actor == actor) && !profile.header.targeting.allow_on_self {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    // Name-directed healing uses player owners; rune self/own-summon rules
    // remain explicitly owned by allowed_targets and the actual master binding.
    if profile.header.targeting.parameter == "player_name"
        && selected_actor.is_some_and(|t| runtime.contains_live_creature(t.actor))
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let target = selected.map(|c| crate::spell::target::CastTarget {
        caster: u64::from(actor.actor_local_id()),
        creature: c.id,
        actor: c.actor.clone(),
        master: creatures
            .iter()
            .find(|m| u64::from(m.actor.actor_local_id()) == c.id)
            .and_then(|m| m.state.master.map(|m| u64::from(m.actor.actor_local_id()))),
    });
    // Self origin satisfies target qualification without adding the caster to damage selection.
    let target = if intent.target == SpellTarget::SelfOrigin {
        let caster = u64::from(actor.actor_local_id());
        Some(crate::spell::target::CastTarget {
            caster,
            creature: caster,
            actor: crate::spell::combat_execution::actor_atom(actor),
            master: None,
        })
    } else {
        target
    };
    let operational = OperationalCastFacts {
        caster_position,
        target_position: matches!(
            intent.target,
            SpellTarget::Position(_) | SpellTarget::AttackTarget | SpellTarget::SelfOrigin
        )
        .then_some(origin),
        target,
        line_of_sight_clear: Some(
            caster_position == origin || sight.contains(&(caster_position, origin)),
        ),
        direction_available,
        wheel_unlocked: None,
        in_protection_zone: caster_protection,
        target_tile_solid: tiles.get(&origin).map(|t| t.solid),
        target_tile_creature: Some(chain_creatures.iter().any(|c| c.position == origin)),
    };
    let world = World {
        origin,
        sight_origin,
        direction: facing,
        caster: ChainCreature {
            id: u64::from(actor.actor_local_id()),
            actor: crate::spell::combat_execution::actor_atom(actor),
            position: caster_position,
        },
        creatures: chain_creatures,
        legal,
        sight,
        tiles,
    };
    let chain_start = ChainStart {
        target: selected_actor.map(|b| b.source_id),
        attacked: None,
    };
    Ok(TargetPhase {
        world,
        operational,
        pvp_targets,
        equipment,
        chain_start,
        bindings,
    })
}

#[allow(clippy::too_many_arguments)]
fn prepare_payment(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    content: &NativeGameplayState,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    owned: &OwnedCastFacts,
    book: &SpellBook,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    command: CommandRef,
    occurrence: &AbilityOccurrence,
    training_occurrence: BuildOccurrence,
    now: SemanticTimeMicros,
    rune: Option<&ItemSpellCastIntent>,
    legacy: Option<&LegacyRuneUse>,
    named: Option<(ExactActorRef, &ParameterSpellCastIntent)>,
    before: &PlayerSpellState,
    caster: &crate::spell::CasterState,
    party: &Option<crate::gameplay_transport::party_spell_owner::SourcePartyWorld>,
    bindings: &[LiveActorBinding],
    world: &World<Direction>,
    operational: &OperationalCastFacts,
    pvp_targets: &[(ExactActorRef, bool)],
    equipment: &[SpellTargetEquipment],
    chain_start: ChainStart,
    caster_position: TilePosition,
    refusal_detail: &mut Option<oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail>,
    draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<PaidPreparation, SpellCastDisposition> {
    let wheel = crate::spell::wheel_formula::WheelFormulaMagic::from_owners(
        owned,
        runtime,
        spell,
        book,
        caster,
        before,
        now.get(),
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let rune_support_target =
        oteryn_gameplay_spell_rules::dispatch_plans::rune_use::ultimate_healing(spell)
            && legacy
                .zip(operational.target.as_ref())
                .is_some_and(|(use_with, target)| {
                    use_with.targets_player(runtime, target.creature)
                        || use_with.targets_protected_actor(runtime, target.creature)
                });
    let mut prepare_paid = |draw: &mut dyn FnMut(i64, i64) -> i64| {
        let mut paid = crate::spell::cast::prepare_ordinary_owner_cast_with_refusal(
            book,
            before,
            spell,
            operational,
            now,
            caster,
            party
                .as_ref()
                .map(|p| p as &dyn crate::spell::party::PartyWorld),
            spell
                .chain
                .as_ref()
                .map(|_| (world as &dyn ChainWorld, chain_start)),
            draw,
            wheel,
            rune_support_target,
        )
        .map_err(|refusal| {
            *refusal_detail = refusal.detail;
            refusal.disposition
        })?;
        item_spell_augments::cooldown(owned, spell, &mut paid.next, &mut paid.anchor, now)?;
        paid.resolution.cooldowns = paid.next.cooldowns.clone();
        Ok(paid)
    };
    // Entire footprint, magnitude prerequisites, owner stores and outbox capacity
    // are qualified using a non-executed preview before consuming the live stream.
    #[cfg(test)]
    eprintln!(
        "SEAM_EVIDENCE ordinary_combat_preview operational_target={} position_target={} direction={} protection={} needs_target={} target_or_direction={}",
        operational.target.is_some(),
        operational.target_position.is_some(),
        operational.direction_available,
        operational.in_protection_zone,
        spell.needs_target,
        spell.target_or_direction
    );
    #[cfg(test)]
    eprintln!(
        "SEAM_EVIDENCE ordinary_combat_preview caster_state pending_training={} level={} owned_magic={:?} qualified_level={} qualified_magic={} vocation_matches={}",
        before.pending_training_checkpoint().is_some(),
        before.character_facts().level,
        before.owned_effective_magic_level(now.get()),
        caster.level,
        caster.magic_level,
        caster.vocation == before.character_facts().vocation
    );
    let mut preview = prepare_paid(&mut |minimum, _| minimum).inspect_err(|_reason| {
        #[cfg(test)]
        eprintln!(
            "SEAM_EVIDENCE ordinary_combat_prepare stage=paid_preview_refused reason={_reason:?}"
        );
    })?;
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=paid_preview_qualified");
    let preview_output = lower(
        runtime,
        states,
        room,
        content,
        charms,
        owned,
        spell,
        intent,
        rune,
        legacy,
        named,
        before,
        &preview,
        caster,
        operational,
        bindings,
        world,
        party,
        pvp_targets,
        equipment,
        command,
        occurrence,
        now,
        &mut |minimum, _| minimum,
    )
    .inspect_err(|_reason| {
        #[cfg(test)]
        eprintln!(
            "SEAM_EVIDENCE ordinary_combat_prepare stage=lower_preview_refused reason={_reason:?}"
        );
    })?;
    #[cfg(test)]
    eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=lower_preview_qualified");
    if let Some(owner) = &preview_output.magnitude {
        owner
            .apply_wheel_cast_state(&mut preview.next)
            .map_err(|_| SpellCastDisposition::Rejected)?;
    }
    let formula = content
        .training_formula()
        .ok_or(SpellCastDisposition::Rejected)?;
    before
        .prepare_paid_training(
            &preview.next,
            &preview.anchor,
            formula,
            training_occurrence,
            now.get(),
        )
        .map_err(|_reason| {
            #[cfg(test)]
            eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=training_or_runtime_preview_refused reason={_reason:?}");
            SpellCastDisposition::Rejected
        })?;
    crate::gameplay_transport::actor_spell::stage_player_batch_with_magnitude(
        runtime, states, &preview_output.batch, Some(preview.next.clone()), preview_output.magnitude.as_ref(),
    ).inspect_err(|_reason| {
        #[cfg(test)]
        eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=player_batch_preview_refused reason={_reason:?}");
    })?;
    runtime
        .stage_spell_batch(&preview_output.batch)
        .map_err(|_reason| {
            #[cfg(test)]
            eprintln!("SEAM_EVIDENCE ordinary_combat_prepare stage=training_or_runtime_preview_refused reason={_reason:?}");
            SpellCastDisposition::Rejected
        })?;
    let preview_requests = crate::spell::ordinary_timer::ordinary_timer_requests(
        runtime,
        spell,
        &preview_output.batch,
        occurrence,
        caster_position,
        &preview_output.delayed,
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let stamp = if preview_requests.is_empty() {
        None
    } else {
        let stamp = runtime
            .issue_owner_work()
            .map_err(|_| SpellCastDisposition::Rejected)?;
        timer_preflight(
            runtime,
            states,
            &preview_output.batch,
            preview_requests,
            stamp,
        )?;
        Some(stamp)
    };
    let mut paid = prepare_paid(draw)?;
    let output = lower(
        runtime,
        states,
        room,
        content,
        charms,
        owned,
        spell,
        intent,
        rune,
        legacy,
        named,
        before,
        &paid,
        caster,
        operational,
        bindings,
        world,
        party,
        pvp_targets,
        equipment,
        command,
        occurrence,
        now,
        draw,
    )?;
    if let Some(owner) = &output.magnitude {
        owner
            .apply_wheel_cast_state(&mut paid.next)
            .map_err(|_| SpellCastDisposition::Rejected)?;
    }
    let training = before
        .prepare_paid_training(
            &paid.next,
            &paid.anchor,
            formula,
            training_occurrence,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    crate::gameplay_transport::actor_spell::stage_player_batch_with_magnitude(
        runtime,
        states,
        &output.batch,
        Some(paid.next.clone()),
        output.magnitude.as_ref(),
    )?;
    runtime
        .stage_spell_batch(&output.batch)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let timers = if output.delayed.is_empty() {
        None
    } else {
        let requests = crate::spell::ordinary_timer::ordinary_timer_requests(
            runtime,
            spell,
            &output.batch,
            occurrence,
            caster_position,
            &output.delayed,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
        Some(timer_preflight(
            runtime,
            states,
            &output.batch,
            requests,
            stamp.ok_or(SpellCastDisposition::Rejected)?,
        )?)
    };
    Ok(PaidPreparation {
        paid: paid.next,
        output,
        training,
        timers,
    })
}
