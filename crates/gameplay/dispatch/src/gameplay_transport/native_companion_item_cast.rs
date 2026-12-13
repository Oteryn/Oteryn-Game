//! Animate Dead is an ordinary acquired Skeleton with its real master/corpse
//! receipt. It never creates or changes the separate Familiar snapshot owner.
//! The root supplies independently current acquisition restrictions; absence
//! of the actual skull/group producer is a refusal before physical allocation.
use super::*;
use crate::durability::spell_item_transaction as item_tx;
use crate::durability::spell_items_abi::{DurableCorpseReservation, SpellItemOperation};
use crate::spell::companion_lifecycle::{AcquisitionOwnerFacts, CompanionSpawnReservation};

const SUCCESS_EFFECT: &str = "appearance:effect/magic_blue";
const SUMMON_SPAWN_EFFECT: &str = "appearance:effect/teleport";

pub(super) fn applicable(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution,Execution::NativeProfile(profile) if profile.spell()["execution"]["native_behavior"]["key"]=="acquire_summon" && profile.spell()["execution"]["native_behavior"]["parameters"]["source"]=="corpse_tile")
}
pub(super) fn direct_applicable(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution,Execution::NativeProfile(profile) if profile.spell()["execution"]["native_behavior"]["key"]=="acquire_summon" && matches!(profile.spell()["execution"]["native_behavior"]["parameters"]["source"].as_str(),Some("named_creature"|"target_creature")))
}
#[derive(Debug)]
pub(super) struct PreparedDirectCompanionState {
    pub(super) reservation: crate::spell::companion_lifecycle::DirectCompanionReservation,
    pub(super) restrictions: AcquisitionOwnerFacts,
}

/// The cast wrapper checks the caster's skull before entering the callback.
/// Summon and Convince do not recheck it in the acquisition planner.
#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
pub(super) async fn read_current_direct_restrictions(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    owned: &OwnedCastFacts,
    _now: SemanticTimeMicros,
    spell: &SpellDefinition,
) -> Result<AcquisitionOwnerFacts, SpellCastDisposition> {
    let Execution::NativeProfile(profile) = &spell.execution else {
        return reject();
    };
    if !direct_applicable(spell)
        || profile.spell()["execution"]["native_behavior"]["parameters"]["refuse_black_skull"]
            != false
    {
        return reject();
    }
    let b = owned.binding();
    let before = states
        .get(runtime, b.actor, b.session)
        .ok_or(SpellCastDisposition::Rejected)?;
    let group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
        tx,
        authority,
        &crate::durability::fresh_admission::FreshAdmissionStore::from_root(root.clone()),
        b.session,
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    Ok(AcquisitionOwnerFacts {
        mana: u64::from(before.vitals().mana),
        has_infinite_mana: group
            .flag("HasInfiniteMana")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        can_summon_all: group
            .flag("CanSummonAll")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        can_convince_all: group
            .flag("CanConvinceAll")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        // Planner's bit is unconsumed for these two qualified profiles. The
        // persisted source binding below explicitly records not_applicable.
        black_skull: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_direct(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    owned: &OwnedCastFacts,
    book: &SpellBook,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    command: CommandRef,
    occurrence: AbilityOccurrence,
    training_occurrence: BuildOccurrence,
    now: SemanticTimeMicros,
    rune: Option<&ItemSpellCastIntent>,
    legacy: Option<&LegacyRuneUse>,
    parameter: Option<&ParameterSpellCastIntent>,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    _draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<PreparedNativeCombatCast, SpellCastDisposition> {
    use crate::spell::combat_batch::{OwnerCombatChange, OwnerCombatEffect};
    use crate::spell::companion_lifecycle::{
        AcquisitionSource, DirectAcquisitionError, reserve_direct_acquisition,
    };
    if !direct_applicable(spell)
        || book.indexed(intent.spell) != Some(spell)
        || content.spell_book().indexed(intent.spell) != Some(spell)
        || intent.aim_at_target
    {
        return reject();
    }
    let Execution::NativeProfile(profile) = &spell.execution else {
        return reject();
    };
    let named =
        profile.spell()["execution"]["native_behavior"]["parameters"]["source"] == "named_creature";
    let b = owned.binding();
    let scope = runtime.binding();
    if b.session != command.game_session_id()
        || authority.command() != command
        || authority.character_id_bytes() != b.character
        || authority.compatible_content_digest() != content.source_digest()
        || b.content_digest != runtime.content_pin().server_artifact_digest()
        || authority.runtime_scope() != scope.runtime_scope()
        || authority.scope_generation() != scope.scope_generation().get()
    {
        return reject();
    }
    let before = states
        .get(runtime, b.actor, b.session)
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    let caster = owned
        .caster(
            &before,
            spell,
            content,
            before.owned_harmony_multiplier(spell)?,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let position = runtime
        .read_actor_position(b.actor)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let origin = tile(position.position());
    let origin_flags = read_tile(tx, authority, room, runtime, objects, origin).await?;
    if origin_flags.present && origin_flags.protection {
        crate::spell::cast::admit_cast_in_protection_zone(&before, spell, now)
            .map_err(|refusal| refusal.disposition)?;
    }
    let roster = runtime
        .positioned_actor_census()
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let mut creatures = Vec::new();
    let (source, target_position, target) = if named {
        if rune.is_some()
            || !matches!(spell.carrier, crate::spell::Carrier::Instant { .. })
            || intent.target != SpellTarget::None
        {
            return reject();
        }
        let input = parameter.ok_or(SpellCastDisposition::TargetRequired)?;
        if input.intent != *intent {
            return reject();
        }
        // Exact source name lookup is resolved only in the active Creature owner.
        let name = input
            .parameter
            .as_ref()
            .filter(|s| !s.is_empty())
            .ok_or(SpellCastDisposition::TargetRequired)?;
        (Some(AcquisitionSource::Named(name.clone())), None, None)
    } else {
        if parameter.is_some()
            || rune.is_none()
            || !matches!(spell.carrier, crate::spell::Carrier::Rune { .. })
        {
            return reject();
        }
        let selected = if intent.target == SpellTarget::AttackTarget {
            Some(
                legacy
                    .and_then(|l| l.creature)
                    .or(attack_target)
                    .ok_or(SpellCastDisposition::TargetRequired)?,
            )
        } else {
            None
        };
        let p = match intent.target {
            SpellTarget::Position(p) => TilePosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            },
            SpellTarget::AttackTarget => {
                let actor = runtime
                    .visible_entities()
                    .creatures
                    .iter()
                    .find(|c| {
                        selected.is_some_and(|e| {
                            e.identity == c.actor.placement_identity()
                                && e.generation == c.generation
                        })
                    })
                    .map(|c| c.actor)
                    .ok_or(SpellCastDisposition::TargetIllegal)?;
                tile(
                    runtime
                        .read_actor_position(actor)
                        .map_err(|_| SpellCastDisposition::TargetIllegal)?
                        .position(),
                )
            }
            _ => return Err(SpellCastDisposition::TargetRequired),
        };
        let group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
            tx,
            authority,
            &crate::durability::fresh_admission::FreshAdmissionStore::from_root(root.clone()),
            b.session,
        )
        .await
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
        let sees_invisible = group.access()
            || group
                .flag("CanSenseInvisibility")
                .ok_or(SpellCastDisposition::NotAvailable)?;
        // Preserve the exact USE/attack selector incarnation when one was supplied;
        // position targeting retains the ordinary lowest-actor selection.
        let mut visible = Vec::new();
        for (actor, pos, session) in &roster {
            if session.is_none()
                && tile(pos.position()) == p
                && selected.is_none_or(|e| e.identity == actor.placement_identity())
            {
                let snapshot = runtime
                    .companion_snapshot(*actor)
                    .map_err(|_| SpellCastDisposition::TargetIllegal)?;
                if sees_invisible || !snapshot.state.conditions.invisible_at(now.get()) {
                    visible.push(snapshot);
                }
            }
        }
        if let Some(snapshot) = visible.into_iter().min_by_key(|m| m.actor.actor_local_id()) {
            let selected_actor = snapshot.actor;
            let target = crate::spell::target::CastTarget {
                caster: u64::from(b.actor.actor_local_id()),
                creature: u64::from(snapshot.actor.actor_local_id()),
                actor: crate::spell::combat_execution::actor_atom(snapshot.actor),
                master: snapshot
                    .state
                    .master
                    .map(|m| u64::from(m.actor.actor_local_id())),
            };
            creatures.push(snapshot);
            (
                Some(AcquisitionSource::Target(selected_actor)),
                Some(p),
                Some(target),
            )
        } else if selected.is_none() && legacy.is_some() {
            (None, Some(p), None)
        } else {
            return Err(SpellCastDisposition::TargetIllegal);
        }
    };
    let mut tiles = BTreeMap::new();
    tiles.insert(origin, origin_flags);
    let mut sight = true;
    if let Some(p) = &target_position {
        for (cell, exempt) in sight_steps(origin, *p)? {
            if let std::collections::btree_map::Entry::Vacant(e) = tiles.entry(cell) {
                e.insert(read_tile(tx, authority, room, runtime, objects, cell).await?);
            }
            if !exempt && tiles[&cell].projectile {
                sight = false;
            }
        }
        if !tiles.contains_key(p) {
            tiles.insert(
                *p,
                read_tile(tx, authority, room, runtime, objects, *p).await?,
            );
        }
    }
    let operational = OperationalCastFacts {
        caster_position: origin,
        target_position,
        target,
        line_of_sight_clear: Some(sight),
        direction_available: position.facing().is_some(),
        wheel_unlocked: None,
        in_protection_zone: tiles[&origin].protection,
        target_tile_solid: target_position.map(|p| tiles[&p].solid),
        target_tile_creature: target_position
            .map(|p| roster.iter().any(|(_, v, _)| tile(v.position()) == p)),
    };
    let Some(source) = source else {
        // The wrapper has already checked skull. Use the ordinary admission
        // order with the real tile facts before diagnosing the missing creature.
        return Err(
            match crate::spell::resolve_native_callback_common(
                spell,
                &caster,
                &before.cooldowns,
                now,
                &operational,
            ) {
                Ok(_) | Err(crate::spell::CastRejection::TargetFactsRequired) => {
                    SpellCastDisposition::TargetRequired
                }
                Err(reason) => crate::spell::cast::disposition(&reason),
            },
        );
    };
    // The common spell checks precede the callback's summon cap and creature cost.
    let paid = crate::spell::cast::prepare_native_callback_owner_cast_with_caster(
        &before,
        spell,
        &operational,
        now,
        &caster,
    )?;
    let restrictions =
        read_current_direct_restrictions(tx, root, authority, runtime, states, owned, now, spell)
            .await?;
    // Dynamic Item/door blockers participate before selecting the extended
    // source position. Exclusions can only narrow the immutable map proof.
    let mut excluded = Vec::new();
    if named {
        for (dx, dy) in [
            (0, 0),
            (-1, 0),
            (0, -1),
            (1, 0),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ] {
            let p = offset(origin, dx, dy)?;
            let flags = match tiles.get(&p).copied() {
                Some(flags) => Some(flags),
                None => read_tile(tx, authority, room, runtime, objects, p)
                    .await
                    .ok(),
            };
            match flags {
                Some(flags) => {
                    tiles.insert(p, flags);
                    if !flags.present || flags.solid || flags.floor_change {
                        excluded.push(cell(p));
                    }
                }
                None => excluded.push(cell(p)),
            }
        }
    }
    let reservation = reserve_direct_acquisition(
        runtime,
        room.movement_cells(),
        b.actor,
        b.session,
        crate::domain::CharacterId::from_bytes(b.character)
            .map_err(|_| SpellCastDisposition::Rejected)?,
        profile,
        source,
        &restrictions,
        &excluded,
    )
    .map_err(|error| match error {
        DirectAcquisitionError::InsufficientMana(_) => SpellCastDisposition::NotEnoughMana,
        DirectAcquisitionError::Other(_) => SpellCastDisposition::TargetIllegal,
    })?;
    if reservation.consume_rune_charge() == named {
        return reject();
    }
    let physical = tile(reservation.position());
    if let std::collections::btree_map::Entry::Vacant(e) = tiles.entry(physical) {
        e.insert(read_tile(tx, authority, room, runtime, objects, physical).await?);
    }
    if !tiles[&physical].present
        || (named && (tiles[&physical].solid || tiles[&physical].floor_change))
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let paid = paid.pay_direct_acquisition(spell, &reservation)?;
    let training = before
        .prepare_direct_acquisition_training(
            &paid.next,
            &paid.anchor,
            content
                .training_formula()
                .ok_or(SpellCastDisposition::NotAvailable)?,
            training_occurrence,
            now.get(),
            &reservation,
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let mut effects = Vec::new();
    if let Some(assignment) = reservation.assignment() {
        effects.push(OwnerCombatEffect {
            target: assignment.actor(),
            sub_ordinal: 0,
            change: OwnerCombatChange::CompanionMaster(Box::new(assignment.clone())),
        });
    }
    let mut source = source_original_intent(intent, rune, parameter)?;
    source["acquisition_black_skull"] = json!("not_applicable");
    let mut binding = json!({"intent":source,"source_definition":format!("{profile:?}"),"source_direct_reservation":format!("{reservation:?}"),"source_current_acquisition_restrictions":format!("{restrictions:?}")});
    if parameter.is_some() {
        binding["parameter_result"] = json!(
            encode_parameter_spell_cast_result(&ParameterSpellCastResult {
                disposition: SpellCastDisposition::Cast,
                feedback: None,
                editor: None
            })
            .map_err(|_| SpellCastDisposition::Rejected)?
        );
    }
    let mut batch = OwnerCombatBatch {
        caster: b.actor,
        attacker: CharacterId::decode(&b.character).map_err(|_| SpellCastDisposition::Rejected)?,
        current_lease_generation: b.lease_generation,
        command,
        occurrence: occurrence.into(),
        anchor: Some(paid.anchor),
        now_us: Some(now),
        now_ms: now.get() / 1000,
        effects,
        deferred: None,
        binding: serde_json::to_vec(&binding).map_err(|_| SpellCastDisposition::Rejected)?,
    };
    use crate::gameplay_transport::spell_presentations::{
        CueTarget, LocatedCueRequest, QualifiedCueTile,
    };
    let mut cues = Vec::new();
    if let Some(p) = spell
        .authored
        .as_ref()
        .and_then(|a| a.header.presentation.as_ref())
        && let Some(binding) = &p.cast_cue
    {
        cues.push(LocatedCueRequest {
            binding: binding.clone(),
            target: CueTarget::Actor(b.actor),
        });
    }
    cues.push(LocatedCueRequest {
        binding: SUCCESS_EFFECT.into(),
        target: CueTarget::Actor(b.actor),
    });
    if named {
        let fact = crate::spell::world_execution::qualified_combat_tile_in_transaction(
            tx,
            authority,
            room,
            runtime,
            objects,
            reservation.position(),
        )
        .await
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
        let cue = QualifiedCueTile::from_current_tile(room, runtime, &fact)
            .map_err(|_| SpellCastDisposition::NotAvailable)?;
        cues.push(LocatedCueRequest {
            binding: SUMMON_SPAWN_EFFECT.into(),
            target: CueTarget::Tile(cue),
        });
    }
    let presentation = states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .prepare_source_definition(runtime, content, intent.spell, spell, &mut batch, cues)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    stage_player_batch(runtime, states, &batch, Some(paid.next.clone()))?;
    runtime
        .stage_spell_batch(&batch)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    Ok(PreparedNativeCombatCast {
        shield_slam_debuff: None,
        outgoing_charms: None,
        leech_inputs: Vec::new(),
        item_spell_leech: (0, 0),
        direct_companion: Some(PreparedDirectCompanionState {
            reservation,
            restrictions,
        }),
        corpse_companion: None,
        field_policy_revision: None,
        carried_target: None,
        item_operations: Vec::new(),
        item_creations: Vec::new(),
        party: None,
        before: before.clone(),
        paid: paid.next,
        batch,
        tile_facts: tiles,
        roster,
        training,
        timers: None,
        magnitude: None,
        facts_binding: b.clone(),
        creatures,
        players: vec![(b.actor, b.session, before)],
        equipment: owned.equipment().clone(),
        presentation: Some(presentation),
        installation: None,
    })
}
/// The returned real reservation still needs pre-SQL physical slot reservation
/// and the matching actual common COMMIT proof before infallible installation.
#[derive(Debug)]
pub(super) struct PreparedCorpseCompanion {
    pub(super) target: TilePosition,
    pub(super) cast: PreparedNativeCombatCast,
    pub(super) spawn: CompanionSpawnReservation,
    pub(super) restrictions: AcquisitionOwnerFacts,
}
#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_with_current_restrictions(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    owned: &OwnedCastFacts,
    book: &SpellBook,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    command: CommandRef,
    occurrence: AbilityOccurrence,
    training_occurrence: BuildOccurrence,
    now: SemanticTimeMicros,
    rune: Option<&ItemSpellCastIntent>,
    current: &AcquisitionOwnerFacts,
) -> Result<PreparedCorpseCompanion, SpellCastDisposition> {
    if !applicable(spell)
        || book.indexed(intent.spell) != Some(spell)
        || content.spell_book().indexed(intent.spell) != Some(spell)
        || rune.is_none()
        || intent.aim_at_target
    {
        return reject();
    }
    let Execution::NativeProfile(profile) = &spell.execution else {
        return reject();
    };
    let b = owned.binding();
    let actual = runtime.binding();
    if authority.command() != command
        || b.session != command.game_session_id()
        || authority.character_id_bytes() != b.character
        || authority.compatible_content_digest() != content.source_digest()
        || authority.runtime_scope() != actual.runtime_scope()
        || authority.scope_generation() != actual.scope_generation().get()
    {
        return reject();
    }
    let group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
        tx,
        authority,
        &crate::durability::fresh_admission::FreshAdmissionStore::from_root(root.clone()),
        b.session,
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    if group.flag("HasInfiniteMana") != Some(current.has_infinite_mana)
        || group.flag("CanSummonAll") != Some(current.can_summon_all)
        || group.flag("CanConvinceAll") != Some(current.can_convince_all)
    {
        return Err(SpellCastDisposition::NotAvailable);
    }
    let before = states
        .get(runtime, b.actor, b.session)
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    if current.mana != u64::from(before.vitals().mana) {
        return reject();
    }
    let caster = owned
        .caster(
            &before,
            spell,
            content,
            before.owned_harmony_multiplier(spell)?,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let position = runtime
        .read_actor_position(b.actor)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let origin = tile(position.position());
    let target = match intent.target {
        SpellTarget::Position(p) => TilePosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        },
        _ => return Err(SpellCastDisposition::TargetRequired),
    };
    let mut tiles = BTreeMap::new();
    tiles.insert(
        origin,
        read_tile(tx, authority, room, runtime, objects, origin).await?,
    );
    // The corpse must be a real existing placed map cell, with the current
    // initialized map/door owners checked independently of the Item receipt.
    let target_fact = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx,
        authority,
        room,
        runtime,
        objects,
        cell(target),
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let target_flags = TileFlags {
        projectile: target_fact.block_projectile(),
        solid: target_fact.block_solid(),
        floor_change: target_fact.floor_change(),
        protection: target_fact.protection_zone(),
        present: target_fact.ground_present(),
    };
    if !target_flags.present {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    for (p, exempt) in sight_steps(origin, target)? {
        if !exempt && p != target && !tiles.contains_key(&p) {
            tiles.insert(
                p,
                read_tile(tx, authority, room, runtime, objects, p).await?,
            );
        }
    }
    tiles.insert(target, target_flags);
    let sight = sight_steps(origin, target)?
        .iter()
        .all(|(p, exempt)| *exempt || tiles.get(p).is_some_and(|t| !t.projectile));
    let roster = runtime
        .positioned_actor_census()
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let occupied = roster.iter().any(|(_, p, _)| tile(p.position()) == target);
    let operational = OperationalCastFacts {
        caster_position: origin,
        target_position: Some(target),
        target: None,
        line_of_sight_clear: Some(sight),
        direction_available: position.facing().is_some(),
        wheel_unlocked: None,
        in_protection_zone: tiles[&origin].protection,
        target_tile_solid: Some(target_flags.solid),
        target_tile_creature: Some(occupied),
    };
    let paid = crate::spell::cast::prepare_native_callback_owner_cast_with_caster(
        &before,
        spell,
        &operational,
        now,
        &caster,
    )?;
    let address = SpellGroundTarget::for_native_tile_read(room, runtime, cell(target))
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let reference = item_tx::current_top_corpse_definition_in_transaction(tx, authority, &address)
        .await
        .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    let policy = content
        .item_policy(&reference.production_key, &reference.revision_ref)
        .ok_or(SpellCastDisposition::NotAvailable)?;
    let definition =
        oteryn_gameplay_durability::durability::native_world_items::QualifiedItemDefinition::from_native_policy(policy)
            .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let corpse = item_tx::prepare_corpse_in_transaction(tx, authority, &address, &definition)
        .await
        .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    let spawn = prepare_corpse_spawn(
        runtime,
        room,
        b.actor,
        b.session,
        crate::domain::CharacterId::from_bytes(b.character)
            .map_err(|_| SpellCastDisposition::Rejected)?,
        profile,
        &corpse,
        current,
    )?;
    // The durable writer expands the reserved contents before retiring the root.
    let operations = vec![SpellItemOperation::ConsumeCorpse(corpse)];
    let mut batch=OwnerCombatBatch{caster:b.actor,attacker:CharacterId::decode(&b.character).map_err(|_|SpellCastDisposition::Rejected)?,current_lease_generation:b.lease_generation,command,occurrence:occurrence.clone().into(),anchor:Some(paid.anchor.clone()),now_us:Some(now),now_ms:now.get()/1000,effects:Vec::new(),deferred:None,binding:serde_json::to_vec(&json!({"intent":source_cast_intent(intent,rune),"source_definition":format!("{profile:?}"),"source_corpse_operations":format!("{operations:?}"),"source_prepared_spawn":format!("{spawn:?}"),"source_current_acquisition_restrictions":format!("{current:?}"),"source_current_group_revision":group.revision()})).map_err(|_|SpellCastDisposition::Rejected)?};
    let mut cues = Vec::new();
    if let Some(p) = spell
        .authored
        .as_ref()
        .and_then(|a| a.header.presentation.as_ref())
        && let Some(binding) = &p.cast_cue
    {
        cues.push(
            crate::gameplay_transport::spell_presentations::LocatedCueRequest {
                binding: binding.clone(),
                target: crate::gameplay_transport::spell_presentations::CueTarget::Actor(b.actor),
            },
        );
    }
    cues.push(crate::gameplay_transport::spell_presentations::LocatedCueRequest {
        binding: SUCCESS_EFFECT.into(),
        target: crate::gameplay_transport::spell_presentations::CueTarget::Tile(
            crate::gameplay_transport::spell_presentations::QualifiedCueTile::from_current_tile(room,runtime,&target_fact)
                .map_err(|_|SpellCastDisposition::NotAvailable)?,
        ),
    });
    let presentation = states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .prepare_source_definition(runtime, content, intent.spell, spell, &mut batch, cues)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let training = before
        .prepare_paid_training(
            &paid.next,
            &paid.anchor,
            content
                .training_formula()
                .ok_or(SpellCastDisposition::Rejected)?,
            training_occurrence,
            now.get(),
        )
        .map_err(|_| SpellCastDisposition::Rejected)?;
    stage_player_batch(runtime, states, &batch, Some(paid.next.clone()))?;
    runtime
        .stage_spell_batch(&batch)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let players = vec![(b.actor, b.session, before.clone())];
    let cast = PreparedNativeCombatCast {
        shield_slam_debuff: None,
        outgoing_charms: None,
        leech_inputs: Vec::new(),
        item_spell_leech: (0, 0),
        direct_companion: None,
        corpse_companion: None,
        field_policy_revision: None,
        carried_target: None,
        item_operations: operations,
        item_creations: Vec::new(),
        party: None,
        before,
        paid: paid.next,
        batch,
        tile_facts: tiles,
        roster,
        training,
        timers: None,
        magnitude: None,
        facts_binding: b.clone(),
        creatures: Vec::new(),
        players,
        equipment: owned.equipment().clone(),
        presentation: Some(presentation),
        installation: None,
    };
    Ok(PreparedCorpseCompanion {
        target,
        cast,
        spawn,
        restrictions: current.clone(),
    })
}

#[allow(clippy::too_many_arguments)]
fn prepare_corpse_spawn(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    actor: ExactActorRef,
    session: GameSessionId,
    character: crate::domain::CharacterId,
    profile: &crate::spell::native::CompiledNativeSpell,
    corpse: &DurableCorpseReservation,
    current: &AcquisitionOwnerFacts,
) -> Result<CompanionSpawnReservation, SpellCastDisposition> {
    let caster = runtime
        .read_actor_position(actor)
        .map_err(|_| SpellCastDisposition::Rejected)?
        .position();
    let target = corpse
        .cell(&runtime.content_pin().map_revision_digest())
        .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    if i32::from(caster.floor) != target.z
        || caster.x.abs_diff(target.x).max(caster.y.abs_diff(target.y)) != 1
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let spawn = crate::spell::companion_lifecycle::prepare_animate_dead(
        runtime,
        room.movement_cells(),
        actor,
        session,
        character,
        profile,
        corpse,
        current,
    )
    .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    if !spawn.consume_rune_charge() {
        return reject();
    }
    Ok(spawn)
}

#[derive(Debug)]
pub(super) struct PreparedCorpseCompanionState {
    pub(super) target: TilePosition,
    pub(super) spawn: CompanionSpawnReservation,
    pub(super) restrictions: AcquisitionOwnerFacts,
}

/// Animate's corpse is reserved and revalidated by the Item owner separately.
/// Its target tile uses the same map facts at preparation and at the write gate.
pub(super) async fn read_corpse_target_tile(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &LocalObjectRuntime,
    position: TilePosition,
) -> Result<TileFlags, SpellCastDisposition> {
    let fact = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx,
        authority,
        room,
        runtime,
        objects,
        cell(position),
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    Ok(TileFlags {
        projectile: fact.block_projectile(),
        solid: fact.block_solid(),
        floor_change: fact.floor_change(),
        protection: fact.protection_zone(),
        present: fact.ground_present(),
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    owned: &OwnedCastFacts,
    book: &SpellBook,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    command: CommandRef,
    occurrence: AbilityOccurrence,
    training_occurrence: BuildOccurrence,
    now: SemanticTimeMicros,
    rune: Option<&ItemSpellCastIntent>,
    _draw: &mut (dyn FnMut(i64, i64) -> i64 + Send),
) -> Result<PreparedNativeCombatCast, SpellCastDisposition> {
    let restrictions =
        read_current_restrictions(tx, root, authority, runtime, states, owned, now).await?;
    let PreparedCorpseCompanion {
        target,
        mut cast,
        spawn,
        restrictions,
    } = prepare_with_current_restrictions(
        tx,
        root,
        authority,
        runtime,
        states,
        room,
        objects,
        content,
        owned,
        book,
        spell,
        intent,
        command,
        occurrence,
        training_occurrence,
        now,
        rune,
        &restrictions,
    )
    .await?;
    cast.corpse_companion = Some(PreparedCorpseCompanionState {
        target,
        spawn,
        restrictions,
    });
    Ok(cast)
}
pub(super) async fn read_current_restrictions(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    owned: &OwnedCastFacts,
    now: SemanticTimeMicros,
) -> Result<AcquisitionOwnerFacts, SpellCastDisposition> {
    let b = owned.binding();
    let before = states
        .get(runtime, b.actor, b.session)
        .ok_or(SpellCastDisposition::Rejected)?;
    let group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
        tx,
        authority,
        &crate::durability::fresh_admission::FreshAdmissionStore::from_root(root.clone()),
        b.session,
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let black = match owned.current_black_skull(now.get()) {
        Some(projection) => qualify_current_black_skull(Some(projection), b, now.get())?,
        // Admitted USE has no cached skull projection. Read the existing PvP
        // owner under this same current session/scope/Character transaction.
        None => {
            crate::durability::pvp_live::read_expert_pvp_context_in_transaction(tx, root, authority)
                .await
                .map_err(|_| SpellCastDisposition::NotAvailable)?
                .1
        }
    };
    Ok(AcquisitionOwnerFacts {
        mana: u64::from(before.vitals().mana),
        has_infinite_mana: group
            .flag("HasInfiniteMana")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        can_summon_all: group
            .flag("CanSummonAll")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        can_convince_all: group
            .flag("CanConvinceAll")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        black_skull: black,
    })
}

fn qualify_current_black_skull(
    projection: Option<&crate::spell::owned_cast_facts::CurrentProjection<bool>>,
    binding: &crate::spell::owned_cast_facts::CastFactsBinding,
    now: u64,
) -> Result<bool, SpellCastDisposition> {
    projection
        .filter(|p| p.current(binding, now))
        .map(|p| p.value)
        .ok_or(SpellCastDisposition::NotAvailable)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod restriction_authority_tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use crate::spell::owned_cast_facts::{CastFactsBinding, CurrentProjection};

    fn current_binding() -> CastFactsBinding {
        let (_, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(93);
        CastFactsBinding {
            actor,
            session,
            character: [7; 16],
            character_revision: 4,
            lease_generation: 1,
            connection_generation: 1,
            player_revision: 3,
            content_digest: [9; 32],
            equipment_revision: 2,
        }
    }

    #[test]
    fn missing_expired_or_unissued_skull_projection_is_unavailable() {
        let binding = current_binding();
        assert_eq!(
            qualify_current_black_skull(None, &binding, 99),
            Err(SpellCastDisposition::NotAvailable)
        );
        let mut projection = CurrentProjection {
            binding: binding.clone(),
            authority_revision: 7,
            valid_until_micros: 100,
            value: false,
        };
        assert_eq!(
            qualify_current_black_skull(Some(&projection), &binding, 99),
            Ok(false)
        );
        assert_eq!(
            qualify_current_black_skull(Some(&projection), &binding, 100),
            Err(SpellCastDisposition::NotAvailable)
        );
        projection.authority_revision = 0;
        assert_eq!(
            qualify_current_black_skull(Some(&projection), &binding, 99),
            Err(SpellCastDisposition::NotAvailable)
        );
    }

    #[test]
    fn skull_projection_cannot_substitute_any_caster_owner_binding() {
        let binding = current_binding();
        let projection = CurrentProjection {
            binding: binding.clone(),
            authority_revision: 7,
            valid_until_micros: 100,
            value: true,
        };
        assert_eq!(
            qualify_current_black_skull(Some(&projection), &binding, 99),
            Ok(true)
        );
        let (mut other_runtime, _, other_session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(94);
        let reservation = other_runtime
            .reserve_fresh_session(binding.session)
            .expect("real second slot");
        let other_actor = other_runtime
            .commit_fresh_session(reservation)
            .expect("real second actor");
        for field in 0..9 {
            let mut actual = binding.clone();
            match field {
                0 => actual.actor = other_actor,
                1 => actual.session = other_session,
                2 => actual.character = [8; 16],
                3 => actual.character_revision += 1,
                4 => actual.lease_generation += 1,
                5 => actual.connection_generation += 1,
                6 => actual.player_revision += 1,
                7 => actual.content_digest = [8; 32],
                _ => actual.equipment_revision += 1,
            }
            assert_eq!(
                qualify_current_black_skull(Some(&projection), &actual, 99),
                Err(SpellCastDisposition::NotAvailable),
                "substituted field {field}"
            );
        }
    }
}

#[cfg(test)]
mod animate_dead_tests {
    use super::*;
    use crate::content::{
        ProjectV2AuthoringProfileData, native_gameplay::test_support::activated_with_loot_tables,
    };
    use crate::foundation::{ChannelContentPin, ChannelId, NodeId, WorldId};
    use oteryn_gameplay_durability::durability::native_world_items::QualifiedItemDefinition;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn id(tag: u8) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes[15] = tag;
        bytes
    }

    fn debug(error: impl std::fmt::Debug) -> String {
        format!("{error:?}")
    }

    fn prepare_at(
        dx: i32,
        dy: i32,
    ) -> TestResult<Result<CompanionSpawnReservation, SpellCastDisposition>> {
        let world = WorldId::decode(&id(1)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let entry = pin.qualified_room();
        let map = crate::map::spell_tiles::tests::movement_arena::world();
        let at = map.start();
        let start = crate::content::NativeEntryStart {
            x: i32::from(at.x),
            y: i32::from(at.y),
            floor: -i16::from(at.floor),
        };
        let room = entry
            .bundle_view(
                map.movement_cells(entry.movement_cells()).map_err(debug)?,
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                start,
            )
            .ok_or("Animate Dead arena")?;
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("native gameplay")?;
        let spell = native.spell_book().rune(3203).ok_or("Animate Dead Rune")?;
        let Execution::NativeProfile(profile) = &spell.execution else {
            return Err("Animate Dead native profile".into());
        };
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(debug)?,
            NodeId::decode(&id(3)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (start.x, start.y, start.floor),
            ),
        )
        .map_err(debug)?;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let session = GameSessionId::decode(&id(4)).map_err(debug)?;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let target = MovementLocalPosition {
            x: start.x + dx,
            y: start.y + dy,
            floor: start.floor,
        };
        let address = SpellGroundTarget::from_native_owner(&room, &runtime, target)?;
        let creature = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target.key == "oteryn:creature.goldhanded_cultist")
            .ok_or("corpse Creature profile")?;
        let ProjectV2AuthoringProfileData::Creature(creature) = &creature.profile.data else {
            return Err("expected Creature profile".into());
        };
        let corpse_ref = creature
            .details
            .as_ref()
            .and_then(|details| details.corpse_item.as_ref())
            .ok_or("Creature corpse definition")?;
        let item = native
            .item_policy(&corpse_ref.key, &corpse_ref.revision)
            .ok_or("corpse Item policy")?;
        let corpse = DurableCorpseReservation {
            item_instance_id: id(5),
            definition: QualifiedItemDefinition::from_native_policy(item)?.definition,
            state_revision: 1,
            top_down_ordinal: 1,
            placement: address.placement(id(6).to_vec()),
            mint_transaction_id: id(7),
            quantity: 1,
            contents: Vec::new(),
        };
        Ok(prepare_corpse_spawn(
            &runtime,
            &room,
            actor,
            session,
            crate::domain::CharacterId::from_bytes(id(8)).map_err(debug)?,
            profile,
            &corpse,
            &AcquisitionOwnerFacts {
                mana: 0,
                has_infinite_mana: false,
                can_summon_all: false,
                can_convince_all: false,
                black_skull: false,
            },
        ))
    }

    #[test]
    fn animate_dead_refuses_non_adjacent_corpse() -> TestResult {
        let result = prepare_at(2, 0)?;
        assert_eq!(
            result
                .as_ref()
                .map(CompanionSpawnReservation::consume_rune_charge),
            Err(&SpellCastDisposition::TargetIllegal)
        );
        Ok(())
    }

    #[test]
    fn animate_dead_adjacent_corpse_raises_skeleton() -> TestResult {
        let spawn = prepare_at(1, 1)?.map_err(debug)?;
        assert_eq!(spawn.creature_definition_key(), "oteryn:creature.skeleton");
        assert!(spawn.consume_rune_charge());
        Ok(())
    }
}
