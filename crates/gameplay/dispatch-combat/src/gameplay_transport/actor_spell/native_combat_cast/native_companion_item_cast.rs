//! Animate Dead is an ordinary acquired Skeleton with its real master/corpse
//! receipt. It never creates or changes the separate Familiar snapshot owner.
//! The root supplies independently current acquisition restrictions; absence
//! of the actual skull/group producer is a refusal before physical allocation.

use crate::ability::AbilityOccurrence;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_build::BuildOccurrence;
use crate::durability::spell_item_transaction as item_tx;
use crate::durability::spell_items_abi::SpellItemOperation;
use crate::foundation::{CharacterId, CommandRef};
use crate::gameplay_transport::actor_spell::native_combat_cast::{cast_roster, cell, offset, read_tile, sight_steps, source_cast_intent, source_original_intent};
use crate::gameplay_transport::actor_spell::owner_commit::stage_player_batch;
use crate::spell::{OperationalCastFacts, SpellBook};
use crate::spell::chain::TilePosition;
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::{PreparedNativeCombatCast, tile};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::native_companion_item_cast::{PreparedCorpseCompanionState, PreparedDirectCompanionState};
use oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse;
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;
use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;
use oteryn_protocol_oteryn::actor_spell::{SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_v2::{ParameterSpellCastIntent, ParameterSpellCastResult, encode_parameter_spell_cast_result};
use serde_json::json;
use std::collections::BTreeMap;
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::spell_familiar_group::FamiliarGroupSnapshot;
use crate::durability::spell_item_transaction::SpellItemAuthority;
use crate::durability::spell_items_abi::DurableCorpseReservation;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast::reject;
use crate::spell::cast::PlayerSpellState;
use crate::spell::companion_lifecycle::{AcquisitionOwnerFacts, CompanionSpawnReservation};
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::spell::{Execution, SpellDefinition};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use sqlx::{Postgres, Transaction};

pub const SUCCESS_EFFECT: &str = "appearance:effect/magic_blue";

pub const SUMMON_SPAWN_EFFECT: &str = "appearance:effect/teleport";

pub fn applicable(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution,Execution::NativeProfile(profile) if profile.spell()["execution"]["native_behavior"]["key"]=="acquire_summon" && profile.spell()["execution"]["native_behavior"]["parameters"]["source"]=="corpse_tile")
}

pub fn direct_applicable(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution,Execution::NativeProfile(profile) if profile.spell()["execution"]["native_behavior"]["key"]=="acquire_summon" && matches!(profile.spell()["execution"]["native_behavior"]["parameters"]["source"].as_str(),Some("named_creature"|"target_creature")))
}

/// Names the closed step that refused a Summon or Convince; the client only learns the
/// disposition. The cause is the step's own error, cut short and without a player identity.
pub fn note_refused(stage: &str, cause: &dyn std::fmt::Debug) {
    let cause: String = format!("{cause:?}")
        .chars()
        .map(|c| match c {
            '=' => '_',
            c if c.is_whitespace() => '_',
            c => c,
        })
        .take(120)
        .collect();
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=companion_cast_refused stage={stage} cause={cause}"
    ));
}

pub fn refused(
    stage: &'static str,
    disposition: SpellCastDisposition,
) -> impl FnOnce(&dyn std::fmt::Debug) -> SpellCastDisposition {
    move |cause| {
        note_refused(stage, cause);
        disposition
    }
}

/// The cast wrapper checks the caster's skull before entering the callback.
/// Summon and Convince do not recheck it in the acquisition planner.
#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
pub async fn read_current_direct_restrictions(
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

/// The interaction view of a far-use rune (`Actions::canUseFar`): 15 by 11 tiles of one floor.
fn corpse_in_reach(caster: (i32, i32, i32), corpse: (i32, i32, i32)) -> bool {
    caster.2 == corpse.2 && caster.0.abs_diff(corpse.0) <= 7 && caster.1.abs_diff(corpse.1) <= 5
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_corpse_spawn(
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
        .map_err(|e| refused("corpse_cell", SpellCastDisposition::TargetIllegal)(&e))?;
    // The rune allows far use (animate_dead_rune.lua:42). The cast admission has checked the
    // sight line and the solid or occupied tile before this.
    if !corpse_in_reach(
        (caster.x, caster.y, i32::from(caster.floor)),
        (target.x, target.y, target.z),
    ) {
        return Err(refused("corpse_reach", SpellCastDisposition::TargetIllegal)(&"out_of_reach"));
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
    .map_err(|e| refused("corpse_spawn", SpellCastDisposition::TargetIllegal)(&e))?;
    if !spawn.consume_rune_charge() {
        return reject();
    }
    Ok(spawn)
}

pub fn current_restrictions(
    group: &FamiliarGroupSnapshot,
    black: Option<bool>,
    owned: &OwnedCastFacts,
    before: &PlayerSpellState,
    now: SemanticTimeMicros,
) -> Result<AcquisitionOwnerFacts, SpellCastDisposition> {
    let b = owned.binding();
    let black = match owned.current_black_skull(now.get()) {
        Some(projection) => qualify_current_black_skull(Some(projection), b, now.get())?,
        None => black.ok_or(SpellCastDisposition::NotAvailable)?,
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

pub fn qualify_current_black_skull(
    projection: Option<&crate::spell::owned_cast_facts::CurrentProjection<bool>>,
    binding: &crate::spell::owned_cast_facts::CastFactsBinding,
    now: u64,
) -> Result<bool, SpellCastDisposition> {
    projection
        .filter(|p| p.current(binding, now))
        .map(|p| p.value)
        .ok_or(SpellCastDisposition::NotAvailable)
}

#[allow(clippy::too_many_arguments)]
pub async fn prepare_direct(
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
    use crate::spell::combat_batch::OwnerCombatChange;
    use crate::spell::combat_batch::OwnerCombatEffect;
    use crate::spell::companion_lifecycle::AcquisitionSource;
    use crate::spell::companion_lifecycle::DirectAcquisitionError;
    use crate::spell::companion_lifecycle::reserve_direct_acquisition;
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
        .map_err(|error| refused("caster", SpellCastDisposition::NotAvailable)(&error))?;
    let position = runtime
        .read_actor_position(b.actor)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let origin = tile(position.position());
    let origin_flags = read_tile(tx, authority, room, runtime, objects, origin).await?;
    if origin_flags.present && origin_flags.protection {
        crate::spell::cast::admit_cast_in_protection_zone(&before, spell, now)
            .map_err(|refusal| refusal.disposition)?;
    }
    let roster = cast_roster(runtime, b.actor)?;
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
                let actor = selected
                    .and_then(|wanted| {
                        runtime
                            .placed_actor_named(wanted.identity)
                            .filter(|actor| actor.actor_local_generation() == wanted.generation)
                    })
                    .filter(|actor| runtime.contains_live_creature(*actor))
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
        for (actor, pos, session) in roster.iter() {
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
        DirectAcquisitionError::Other(error) => {
            refused("reserve", SpellCastDisposition::TargetIllegal)(&error)
        }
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
    let paid = paid
        .pay_direct_acquisition(spell, &reservation)
        .map_err(|disposition| refused("pay", disposition)(&disposition))?;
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
        .map_err(|error| refused("training", SpellCastDisposition::Rejected)(&error))?;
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
    use crate::spell::spell_presentations::CueTarget;
    use crate::spell::spell_presentations::LocatedCueRequest;
    use crate::spell::spell_presentations::QualifiedCueTile;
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
    crate::gameplay_transport::rune_use_bridge::replay::bind_original_use(
        &mut batch, legacy, rune,
    )?;
    let presentation = states
        .presentations
        .as_mut()
        .ok_or(SpellCastDisposition::Rejected)?
        .prepare_source_definition(runtime, content, intent.spell, spell, &mut batch, cues)
        .map_err(|error| refused("presentation", SpellCastDisposition::Rejected)(&error))?;
    stage_player_batch(runtime, states, &batch, Some(paid.next.clone()))
        .map_err(|disposition| refused("player_batch", disposition)(&disposition))?;
    runtime
        .stage_spell_batch(&batch)
        .map_err(|error| refused("spell_batch", SpellCastDisposition::Rejected)(&error))?;
    Ok(PreparedNativeCombatCast {
        field_removal: None,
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

pub async fn read_group(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
) -> Result<FamiliarGroupSnapshot, SpellCastDisposition> {
    let group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
        tx,
        authority,
        &crate::durability::fresh_admission::FreshAdmissionStore::from_root(root.clone()),
        authority.game_session_id(),
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    #[cfg(any(test, feature = "test-support"))]
    crate::gameplay_transport::rune_use_bridge::test_faults::after_read(
        crate::gameplay_transport::rune_use_bridge::test_faults::Read::Group,
    )
    .await;
    Ok(group)
}

pub async fn read_corpse(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    content: &NativeGameplayState,
    address: &SpellGroundTarget,
) -> Result<DurableCorpseReservation, SpellCastDisposition> {
    let reference = item_tx::current_top_corpse_definition_in_transaction(tx, authority, address)
        .await
        .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    let policy = content
        .item_policy(&reference.production_key, &reference.revision_ref)
        .ok_or(SpellCastDisposition::NotAvailable)?;
    let definition =
        oteryn_gameplay_durability::durability::native_world_items::QualifiedItemDefinition::from_native_policy(policy)
            .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let corpse = item_tx::prepare_corpse_in_transaction(tx, authority, address, &definition)
        .await
        .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    #[cfg(any(test, feature = "test-support"))]
    crate::gameplay_transport::rune_use_bridge::test_faults::after_read(
        crate::gameplay_transport::rune_use_bridge::test_faults::Read::Corpse,
    )
    .await;
    Ok(corpse)
}

/// The returned real reservation still needs pre-SQL physical slot reservation
/// and the matching actual common COMMIT proof before infallible installation.
#[allow(clippy::too_many_arguments)]
pub async fn prepare(
    tx: &mut Transaction<'_, Postgres>,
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
    group: &FamiliarGroupSnapshot,
    black: Option<bool>,
    corpse: Result<DurableCorpseReservation, SpellCastDisposition>,
    staged_tiles: Option<&crate::gameplay_transport::actor_spell::native_combat_cast::native_animate_read::AnimateTiles>,
) -> Result<PreparedNativeCombatCast, SpellCastDisposition> {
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
    let before = states
        .get(runtime, b.actor, b.session)
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    let current = current_restrictions(group, black, owned, &before, now)?;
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
    let (target_flags, cue) = if let Some(staged) = staged_tiles {
        tiles.insert(origin, staged.get(origin)?);
        for (position, exempt) in sight_steps(origin, target)? {
            if !exempt && position != target && !tiles.contains_key(&position) {
                tiles.insert(position, staged.get(position)?);
            }
        }
        (staged.target_flags, staged.cue.clone())
    } else {
        tiles.insert(
            origin,
            read_tile(tx, authority, room, runtime, objects, origin).await?,
        );
        // Mutable source cells need their committed initialization provenance.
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
        let flags = TileFlags {
            projectile: target_fact.block_projectile(),
            solid: target_fact.block_solid(),
            floor_change: target_fact.floor_change(),
            protection: target_fact.protection_zone(),
            present: target_fact.ground_present(),
        };
        let cue = crate::spell::spell_presentations::QualifiedCueTile::from_current_tile(
            room,
            runtime,
            &target_fact,
        )
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
        for (position, exempt) in sight_steps(origin, target)? {
            if !exempt && position != target && !tiles.contains_key(&position) {
                tiles.insert(
                    position,
                    read_tile(tx, authority, room, runtime, objects, position).await?,
                );
            }
        }
        (flags, cue)
    };
    if !target_flags.present {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    tiles.insert(target, target_flags);
    let sight = sight_steps(origin, target)?
        .iter()
        .all(|(p, exempt)| *exempt || tiles.get(p).is_some_and(|t| !t.projectile));
    let roster = cast_roster(runtime, b.actor)?;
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
    let corpse = corpse?;
    let spawn = prepare_corpse_spawn(
        runtime,
        room,
        b.actor,
        b.session,
        crate::domain::CharacterId::from_bytes(b.character)
            .map_err(|_| SpellCastDisposition::Rejected)?,
        profile,
        &corpse,
        &current,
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
        cues.push(crate::spell::spell_presentations::LocatedCueRequest {
            binding: binding.clone(),
            target: crate::spell::spell_presentations::CueTarget::Actor(b.actor),
        });
    }
    cues.push(crate::spell::spell_presentations::LocatedCueRequest {
        binding: SUCCESS_EFFECT.into(),
        target: crate::spell::spell_presentations::CueTarget::Tile(cue),
    });
    crate::gameplay_transport::rune_use_bridge::replay::bind_original_use(
        &mut batch, legacy, rune,
    )?;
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
    Ok(PreparedNativeCombatCast {
        field_removal: None,
        shield_slam_debuff: None,
        outgoing_charms: None,
        leech_inputs: Vec::new(),
        item_spell_leech: (0, 0),
        direct_companion: None,
        corpse_companion: Some(PreparedCorpseCompanionState {
            target,
            spawn,
            restrictions: current,
            group: group.clone(),
        }),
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
    })
}

#[cfg(test)]
#[test]
fn animate_dead_reaches_every_corpse_of_the_far_use_view() {
    let caster = (100, 200, 7);
    for (dx, dy) in [(0, 0), (1, 1), (2, 0), (-7, 5), (7, -5)] {
        assert!(corpse_in_reach(caster, (100 + dx, 200 + dy, 7)));
    }
    for corpse in [(108, 200, 7), (100, 206, 7), (101, 200, 6)] {
        assert!(!corpse_in_reach(caster, corpse));
    }
}
