//! Native scheduled player-targeted attacks from every admitted creature's source closure.
//! Timing, chance, damage, replay and lethal consequences stay in their existing owners.
mod ghulosh_beam;
use super::*;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::creature_damage_spell::{SpellSource, SpellWorldReader};
use crate::foundation::{ExactActorRef, GameSessionId, MovementLocalPosition, RuntimeWorkStamp};
use oteryn_gameplay_content::content::creature_attack_geometry::Facing;
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::phosphorus_field;
use std::collections::BTreeMap;

use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::{PreparationError, SourceShape, current_player_combat_facts, current_registered_player_combat_facts, finish_source_reader, prepare_source_reader_checked, source_facing};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::{CurrentTarget, ReferenceParties, record_native_player_hit};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::{area_sight_origin, record_hits};

pub(super) mod composed;
mod timers;

pub(crate) async fn read_reference_parties(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    authority: &crate::durability::spell_item_transaction::SpellItemScopeAuthority,
    root: &crate::durability::DurabilityRoot,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    enabled: bool,
) -> ReferenceParties {
    if !enabled {
        return BTreeMap::new();
    }
    let Ok(census) = runtime.positioned_player_census() else {
        return BTreeMap::new();
    };
    // Resolve each actor's Character from the journal once. Membership never comes from a cache.
    let mut views = Vec::new();
    for (actor, _, session) in census {
        let Ok(view) =
            crate::durability::world_party::read_world_party_for_scope_actor_in_transaction(
                tx, root, authority, runtime, actor, session,
            )
            .await
        else {
            return BTreeMap::new();
        };
        views.push((actor, session, view));
    }
    join_reference_parties(runtime, states, &views)
}

/// The same basis from the party snapshots in memory. A player the copy lacks
/// leaves every reference level unknown, as an unavailable row does above.
pub(super) fn reference_parties_from_facts(
    facts: &crate::durability::monster_turn_facts::MonsterTurnFacts,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    enabled: bool,
) -> ReferenceParties {
    if !enabled {
        return BTreeMap::new();
    }
    let Ok(census) = runtime.positioned_player_census() else {
        return BTreeMap::new();
    };
    let players = census
        .into_iter()
        .map(|(actor, _, session)| (actor, session))
        .collect::<Vec<_>>();
    let Some(views) = facts.party_views(runtime, &players) else {
        return BTreeMap::new();
    };
    let views = views
        .into_iter()
        .zip(players)
        .map(|((actor, view), (_, session))| (actor, session, view))
        .collect::<Vec<_>>();
    join_reference_parties(runtime, states, &views)
}

/// Join each party's members with the positions and levels this Channel holds now.
fn join_reference_parties(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    views: &[(
        ExactActorRef,
        GameSessionId,
        crate::foundation::PartySnapshot,
    )],
) -> ReferenceParties {
    let mut parties = BTreeMap::new();
    let mut physical = BTreeMap::new();
    for (actor, session, view) in views {
        let Ok(position) = runtime.read_actor_position(*actor) else {
            return BTreeMap::new();
        };
        physical.insert(
            view.character,
            (
                position.position(),
                states
                    .get(runtime, *actor, *session)
                    .map(|state| state.character_facts().level),
            ),
        );
    }
    for (actor, _, view) in views {
        if view.party_id.is_none() {
            continue;
        }
        let mut members = Vec::new();
        let mut available = true;
        // World membership is bounded to 50 principals. Physical data is joined once per member,
        // rather than rescanning all local actors or issuing another query for each pair.
        for member in &view.members {
            match physical.get(&member.character) {
                Some((position, Some(level)))
                    if member.presence != crate::foundation::PartyPresence::Offline
                        && (member.presence != crate::foundation::PartyPresence::Channel
                            || runtime.binding().channel_id().is_some_and(|channel| {
                                member.channel == Some(*channel.as_bytes())
                            })) =>
                {
                    members.push((*position, *level));
                }
                Some(_) => {
                    available = false;
                    break;
                }
                None if member.presence == crate::foundation::PartyPresence::Channel
                    && runtime
                        .binding()
                        .channel_id()
                        .is_some_and(|channel| member.channel == Some(*channel.as_bytes())) =>
                {
                    available = false;
                    break;
                }
                None => {}
            }
        }
        if available {
            parties.insert(actor.placement_identity(), members);
        }
    }
    parties
}

pub(super) fn is_detached_ghulosh_beam(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    native: &NativeGameplayState,
    pending: &retained::PendingProfilePass,
) -> Result<bool, ()> {
    if !pending.consumers_ready()? {
        return Ok(false);
    }
    let (cursor, entry) = pending.current()?;
    let Some(entry) = entry else {
        return Ok(false);
    };
    let proposal = entry.proposal;
    if !matches!(
        cursor,
        retained::Cursor::Proposal(_, retained::Consumer::Physical)
    ) || proposal.ability.key != crate::content::bosses::activity_template::library::DEATH_BEAM
    {
        return Ok(false);
    }
    let Some(mut source) = source_for(runtime, native, &proposal) else {
        return Ok(false);
    };
    Ok(proposal.ability == source.ability
        && states
            .native_callbacks
            .qualify_ghulosh_beam(proposal.issuer, &mut source)?)
}

// Runtime, Item transaction and player states stay locked from these independent reads
// through execution. Each pulse uses facts for its own source, target and current owner stamp.
#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_proposals(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    proposals: &[ProfileAbilityProposal],
    parties: &ReferenceParties,
    now: u64,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    native_health_names: &crate::gameplay_transport::source_names::NativeHealthNamesData,
    world: Option<&crate::map::boot::BundleMap>,
) -> Result<(), ()> {
    for proposal in proposals {
        if proposal.list != crate::ai_think::profile_schedule::ScheduleList::Attack
            || proposal.ability.key == crate::content::native_monster_callbacks::CANDY_HORROR_WAVE
        {
            continue;
        }
        let Some(mut parent_source) = source_for(runtime, native, proposal) else {
            if let Some(source) = composed::source_for(runtime, native, proposal) {
                composed::execute(
                    runtime,
                    states,
                    attack,
                    room,
                    native,
                    map,
                    &source,
                    proposal,
                    parties,
                    now,
                    charms,
                    native_health_names,
                )
                .await?;
            }
            continue;
        };
        if states
            .native_callbacks
            .qualify_ghulosh_beam(proposal.issuer, &mut parent_source)?
        {
            if proposal.ability != parent_source.ability {
                continue;
            }
            // The retained pass hands this beam to its detached reader before
            // ordinary physical execution. Refuse if it reaches this path.
            return Err(());
        }
        let source = match parent_source.selected_variant(proposal) {
            Ok(Some((_, child))) => child,
            Ok(None) => &parent_source,
            Err(_) => continue,
        };
        let phosphorus_curse = source.ability.key == "oteryn:ability.spell.phosphorus_curse";
        // Keep the event's exact source qualification even though the current cycle
        // also supports ordinary conditions and composed monster attacks.
        if phosphorus_curse
            && (super::super::quest_callbacks::phosphorus::owns_final_curse(
                states,
                runtime,
                proposal.issuer,
            ) || !native.creature_profiles().records.iter().any(|record| {
                oteryn_gameplay_encounters::bosses::summer_2026::is_phosphorus_curse(record, source)
            }))
        {
            continue;
        }
        let stamp = runtime.issue_owner_work().map_err(|_| ())?;
        let reader = prepare_source_reader_checked(
            runtime,
            states,
            attack,
            room,
            native,
            map,
            SourceShape::Spell(source),
            proposal,
            parties,
            now,
            stamp,
            source.chain.is_some(),
            None,
            None,
        )
        .await;
        let mut reader = match reader {
            Ok(reader) => reader,
            Err(PreparationError::Unavailable) => return Err(()),
            Err(PreparationError::Refused) => {
                // This branch has not published HP. An aborted/lost read is not
                // a known source refusal that may consume the retained proposal.
                if !map.validate_transaction(runtime).await {
                    return Err(());
                }
                continue;
            }
        };
        if let Some(chain) = &source.chain {
            let prepared = timers::prepare_chain_map(
                runtime,
                map,
                &reader,
                chain.chain_asset_binding.is_some(),
                stamp,
                attack,
                now,
            )
            .await;
            let mut facts = match prepared {
                Ok(facts) => facts,
                Err(PreparationError::Unavailable) => return Err(()),
                Err(PreparationError::Refused) => {
                    if !map.validate_transaction(runtime).await {
                        return Err(());
                    }
                    continue;
                }
            };
            if states.monster_chains.is_none() {
                states.monster_chains =
                    crate::creature_chain_attack::ChainOwner::new_current(runtime).ok();
            }
            if let Some(chains) = &mut states.monster_chains {
                let _ = chains.schedule_current(
                    runtime,
                    stamp,
                    source,
                    proposal,
                    &mut reader,
                    &mut facts,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now),
                );
            }
        } else {
            apply_damage_spell(
                runtime,
                states,
                attack,
                room,
                native,
                proposal,
                &parent_source,
                &mut reader,
                now,
                charms,
                phosphorus_curse,
                false,
                world,
            )?;
        }
    }
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "the physical spell publishes into the current combat owners"
)]
fn apply_damage_spell(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
    parent_source: &SpellSource,
    reader: &mut CurrentTarget<'_>,
    now: u64,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    phosphorus_curse: bool,
    ghulosh_beam: bool,
    world: Option<&crate::map::boot::BundleMap>,
) -> Result<(), ()> {
    let mut spells = std::mem::take(&mut states.monster_spells);
    let hunter_arrow = parent_source.ability.key == "oteryn:ability.creature.hunter.attack-2";
    let previous_cast = if hunter_arrow {
        spells.retained_activity_time(proposal.issuer, proposal.list, proposal.entry_index)
    } else {
        None
    };
    // Reflection can retire the caster during the successful damage commit.
    let arrow = if hunter_arrow {
        capture_hunter_arrow(runtime, room, proposal, reader.stamp)
    } else {
        None
    };
    let execute = if phosphorus_curse {
        crate::creature_damage_spell::DamageSpellOwner::execute_current_target_condition
    } else {
        crate::creature_damage_spell::DamageSpellOwner::execute_current
    };
    let result = execute(
        &mut spells,
        runtime,
        reader.stamp,
        &mut super::super::attack::charm_combat::source_vitals::CharmSourceVitals {
            states,
            attack,
            catalogue: charms,
            root: GameplayDecisionRoot::from_bytes(native.source_digest()),
        },
        parent_source,
        proposal,
        reader,
        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now),
    );
    let activity_time =
        spells.retained_activity_time(proposal.issuer, proposal.list, proposal.entry_index);
    states.monster_spells = spells;
    if let Ok(outcome) = result {
        if let Some((facts, cue)) = arrow
            && activity_time.is_some()
            && activity_time != previous_cast
            && outcome
                .targets
                .iter()
                .any(|(target, hit)| *target == proposal.target && hit.is_ok())
        {
            facts.emit_creature_visual(runtime, cue);
        }
        if phosphorus_curse && let Some(world) = world {
            for (actor, result) in &outcome.targets {
                if result.as_ref().is_ok_and(|hit| hit.condition_only_applied)
                    && phosphorus_field::project(runtime, room.movement_cells(), world, *actor, now)
                {
                    states.owner_wake.notify_one();
                }
            }
        }
        if activity_time.is_some_and(|accepted| accepted.get() == now) {
            let _ = runtime.drome_role_attack_started(proposal.issuer, now);
        }
        if ghulosh_beam {
            states.native_callbacks.commit_ghulosh_beam(
                runtime,
                room,
                proposal.issuer,
                proposal.occurrence.id().as_str(),
                &reader.source_visual_positions(),
                outcome.requested,
                now,
                |runtime, actor, lethal| {
                    let activity = attack.shared_experience_cells();
                    super::super::kill_reward::record_creature_kill(
                        runtime,
                        super::super::kill_reward::KillSink {
                            prey: Some(states),
                            queue: attack.kills(),
                            rewards: native.reward_table(),
                            activity: &activity,
                            charms: Some(charms),
                        },
                        actor,
                        lethal,
                        now / 1_000,
                        Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now)),
                    );
                },
            )?;
        }
        if let Some(activity_time) = activity_time
            && let Ok(snapshot) = runtime.companion_snapshot(proposal.issuer)
        {
            for (target, hit) in &outcome.targets {
                if let Ok(hit) = hit
                    && let Some((_, session)) =
                        reader.players.iter().find(|(actor, _)| actor == target)
                {
                    states.prey_activity(runtime, *target, *session, super::super::prey::PreyActivity {
                    creature: &snapshot.state.policy.definition_key,
                    kind: if hit.damage.is_some_and(|damage| damage.applied > 0) {
                        oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::ReceivedDamage
                    } else {
                        oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::Attacked
                    },
                    now: activity_time.get(),
                });
                }
            }
        }
        record_hits(
            runtime,
            states,
            attack,
            Some(proposal.issuer),
            &reader.players,
            outcome,
            now,
        );
    }
    Ok(())
}

fn capture_hunter_arrow<'a>(
    runtime: &ChannelRuntimeV1,
    room: &'a QualifiedNativeEntryRoom,
    proposal: &ProfileAbilityProposal,
    stamp: RuntimeWorkStamp,
) -> Option<(
    &'a crate::map::facts::BundleFacts,
    crate::map::facts::CreatureVisualCue,
)> {
    use super::super::soul_war_scene::wire_position;
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle;
    use crate::map::{boot::BundleCollisionIndexExt, facts::CreatureVisualCue};

    let Bundle(index) = room.movement_cells().index() else {
        return None;
    };
    // Canary hunter.lua:103 uses the arrow projectile. CONST_ANI_ARROW is 3
    // in content/presentations/bindings/client-ids.json.
    let from = wire_position(
        runtime
            .read_actor_position(proposal.issuer)
            .ok()?
            .position(),
    )?;
    let to = wire_position(
        runtime
            .read_actor_position(proposal.target)
            .ok()?
            .position(),
    )?;
    let cue = CreatureVisualCue::missile(runtime, stamp, proposal.issuer, from, to, 3)?;
    Some((&index.map().facts, cue))
}

fn native_source_profiles<'a>(
    native: &NativeGameplayState,
    record: &'a crate::content::native_gameplay::CreatureProfileRecord,
    source_overlay: bool,
) -> Option<std::borrow::Cow<'a, [crate::content::ProjectV2AuthoringProfile]>> {
    let profiles = &record.attack_definitions.as_ref()?.profiles;
    let soul_war = source_overlay
        .then(|| native.soul_war_source_attacks(&record.profile.target))
        .flatten();
    let omrafir = native.omrafir_source_attacks(&record.profile.target);
    let Some(behavior) = soul_war
        .as_ref()
        .map(|source| source.behavior())
        .or_else(|| omrafir.as_ref().map(|source| source.behavior()))
    else {
        return Some(std::borrow::Cow::Borrowed(profiles));
    };
    // Project only the sealed complete source schedule. Original Creature,
    // Ability, Effect, Formula and record bodies remain byte-for-byte native.
    // Their actual restored entry index therefore reaches their existing
    // constructor, RNG and replay owner without rewriting the proposal.
    let reference = &record.behavior.as_ref()?.target;
    let mut positions = profiles
        .iter()
        .enumerate()
        .filter(|(_, profile)| profile.target == *reference);
    let (index, profile) = positions.next()?;
    if positions.next().is_some()
        || !matches!(
            profile.data,
            crate::content::ProjectV2AuthoringProfileData::Behavior(_)
        )
    {
        return None;
    }
    let mut projected = profiles.clone();
    projected[index].data =
        crate::content::ProjectV2AuthoringProfileData::Behavior(behavior.clone());
    Some(std::borrow::Cow::Owned(projected))
}

/// Whether this spell can meet a player. One that a wild creature casts at another creature does
/// so only with its area; the rest of it belongs to the owner of the casts on creatures.
pub(super) fn reaches_players(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
) -> bool {
    if proposal.list != crate::ai_think::profile_schedule::ScheduleList::Attack
        || runtime.positioned_player_session(proposal.target).is_some()
        || runtime.companion_snapshot(proposal.target).is_err()
    {
        return true;
    }
    source_for(runtime, native, proposal).is_some_and(|parent| {
        let source = match parent.selected_variant(proposal) {
            Ok(Some((_, child))) => child,
            Ok(None) => &parent,
            Err(_) => return false,
        };
        source.area.is_some() && source.chain.is_none()
    })
}

fn source_for(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
) -> Option<SpellSource> {
    let creature = runtime.companion_snapshot(proposal.issuer).ok()?;
    let role =
        crate::monster_summon::current_source_creature_role(runtime, proposal.issuer).ok()?;
    if !matches!(
        role,
        crate::monster_summon::CurrentSourceCreatureRole::Ordinary
            | crate::monster_summon::CurrentSourceCreatureRole::IntrinsicMonsterSummon(_)
    ) {
        return None;
    }
    let record = native.creature_record_at(
        &creature.state.policy.definition_key,
        &creature.state.policy.definition_revision,
    )?;
    let definitions = record.attack_definitions.as_ref()?;
    let profiles = native_source_profiles(
        native,
        record,
        matches!(
            runtime.binding().runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ),
    )?;
    SpellSource::from_native(
        &record.profile.target,
        proposal.entry_index,
        &definitions.records,
        &profiles,
        native.source_digest(),
    )
    .ok()
}

#[allow(clippy::too_many_arguments)]
async fn prepare_reader<'native>(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &'native NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    source: &SpellSource,
    proposal: &ProfileAbilityProposal,
    parties: &ReferenceParties,
    now: u64,
    stamp: RuntimeWorkStamp,
    chain_candidates: bool,
    chain_origin: Option<MovementLocalPosition>,
) -> Result<CurrentTarget<'native>, PreparationError> {
    prepare_source_reader_checked(
        runtime,
        states,
        attack,
        room,
        native,
        map,
        SourceShape::Spell(source),
        proposal,
        parties,
        now,
        stamp,
        chain_candidates,
        chain_origin,
        None,
    )
    .await
}

/// The actual native event selects explicit spectator IDs, not AI visibility or sight.
#[allow(
    clippy::too_many_arguments,
    reason = "source event facts retain the existing runtime, target protection and physical map owners"
)]
pub(in crate::gameplay_transport) async fn prepare_mushroom_reader<'native>(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &'native NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    source: &crate::creature_damage_spell::native_event::MushroomThinkSource,
    now: u64,
    stamp: RuntimeWorkStamp,
) -> Option<CurrentTarget<'native>> {
    if !source.current(runtime) {
        return None;
    }
    let issuer = source.actor();
    let from = runtime.read_actor_position(issuer).ok()?.position();
    let mut players = Vec::new();
    let mut facts = Vec::new();
    let mut source_damage = Vec::new();
    let mut tiles = BTreeMap::new();
    for (target, _, session) in runtime.positioned_melee_player_rows().ok()? {
        let Some(session) = session else {
            continue;
        };
        let to = runtime.read_actor_position(target).ok()?.position();
        if to.floor != from.floor
            || i64::from(to.x).abs_diff(i64::from(from.x)) > 3
            || i64::from(to.y).abs_diff(i64::from(from.y)) > 3
            || states.is_dead(target)
        {
            continue;
        }
        if states.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return None;
        }
        map.read(runtime, to).await?;
        let (current, policy) = current_player_combat_facts(
            runtime,
            states,
            attack,
            room,
            issuer,
            target,
            session,
            now,
            Some("life_drain"),
            true,
            None,
        )?;
        tiles.insert((to.x, to.y, to.floor), Some(true));
        players.push((target, session));
        facts.push(current);
        source_damage.push((target, policy));
    }
    if players.len() > 64 || !map.validate_transaction(runtime).await {
        return None;
    }
    Some(CurrentTarget {
        native,
        source_draw: None,
        retained_caster: None,
        stamp,
        players,
        issuer,
        element: Some("life_drain".into()),
        facing: Facing::North,
        facts,
        tiles,
        source_damage,
    })
}

/// Reads the callback's actual AI target. The caller validates this same map
/// transaction after source preparation and before the synchronous HP commit.
#[allow(
    clippy::too_many_arguments,
    reason = "the source callback retains its actual boss, target, room and physical map owner"
)]
pub(in crate::gameplay_transport) async fn prepare_rotten_massive_reader<'native>(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &'native NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    source: &crate::creature_damage_spell::native_event::rotten_massive::RottenMassiveSource,
    target: ExactActorRef,
    session: GameSessionId,
    now: u64,
    stamp: RuntimeWorkStamp,
) -> Option<CurrentTarget<'native>> {
    use crate::player_lethal::PlayerLethalVitals;
    let (health, _, _) = states.source_player_health_including_dead(runtime, target, session)?;
    if !source.current(runtime)
        || (health > 0
            && (states.has_pending_spell_commit(target, session)
                || runtime.assert_actor_spell_unreserved(target).is_err()))
    {
        return None;
    }
    let issuer = source.actor();
    let from = runtime.read_actor_position(issuer).ok()?.position();
    let to = runtime.read_actor_position(target).ok()?.position();
    map.read(runtime, from).await?;
    map.read(runtime, to).await?;
    // Agony uses these actual protection/identity facts, but skips elemental
    // equipment blocking in its source-qualified damage preparation. HP0 still
    // needs the same canCombat facts for the source visual and continuation.
    let fact_element = if source.kind().element() == "agony" {
        "undefined"
    } else {
        "energy"
    };
    let (current, policy) = current_registered_player_combat_facts(
        runtime,
        states,
        attack,
        room,
        issuer,
        target,
        session,
        now,
        Some(fact_element),
        true,
        None,
    )?;
    Some(CurrentTarget {
        native,
        source_draw: None,
        retained_caster: None,
        stamp,
        players: vec![(target, session)],
        issuer,
        element: Some(source.kind().element().into()),
        facing: Facing::North,
        facts: vec![current],
        tiles: BTreeMap::from([((to.x, to.y, to.floor), Some(true))]),
        source_damage: vec![(target, policy)],
    })
}

/// Original pending deadlines from the actual current windup and chain owners.
pub(in crate::gameplay_transport) fn next_source_due_time(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
) -> Result<Option<u64>, ()> {
    let windup = states
        .monster_spells
        .next_windup_due_time_current(runtime)
        .map_err(|_| ())?;
    let chain = states
        .monster_chains
        .as_ref()
        .map(|owner| owner.next_due_time_current(runtime))
        .transpose()
        .map_err(|_| ())?
        .flatten();
    Ok(windup.into_iter().chain(chain).map(|due| due.get()).min())
}

/// The arbiter limits original deadlines; fresh Map/combat facts and committed
/// effects use the independent actual execution time.
#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) async fn drain_due_through(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    parties: &ReferenceParties,
    through: u64,
    execution_now: u64,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
) -> Result<(), ()> {
    let _ = next_source_due_time(runtime, states)?;
    timers::drain_through(
        runtime,
        states,
        attack,
        room,
        native,
        map,
        parties,
        through,
        execution_now,
        charms,
    )
    .await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> MovementLocalPosition {
        MovementLocalPosition { x, y, floor: 7 }
    }

    #[test]
    fn area_sight_uses_the_center_neighbor_from_the_donor() {
        assert_eq!(area_sight_origin(at(0, 0), at(8, 2)), Some(at(7, 2)));
        assert_eq!(area_sight_origin(at(0, 0), at(2, 8)), Some(at(2, 7)));
        assert_eq!(area_sight_origin(at(0, 0), at(8, 8)), Some(at(7, 7)));
        assert_eq!(area_sight_origin(at(8, 8), at(0, 0)), Some(at(1, 1)));
        assert_eq!(area_sight_origin(at(0, 0), at(0, 0)), Some(at(0, 0)));
    }

    #[test]
    fn area_sight_refuses_another_floor_and_handles_coordinate_extremes() {
        let mut other_floor = at(0, 0);
        other_floor.floor = 8;
        assert_eq!(area_sight_origin(other_floor, at(0, 0)), None);
        assert_eq!(
            area_sight_origin(at(i32::MIN, i32::MIN), at(i32::MAX, i32::MAX)),
            Some(at(i32::MAX - 1, i32::MAX - 1)),
        );
    }
    #[test]
    fn srx3_source_overlay_preserves_original_damage_body_at_restored_index()
    -> Result<(), Box<dyn std::error::Error>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                let world = crate::content::native_gameplay_test_world_id()
                    .map_err(|error| format!("{error:?}"))?;
                let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../content/spells.manifest.json");
                let native = crate::content::native_gameplay::retained_callback_native_fixture_at(
                    world, &manifest,
                );
                let mut checked = 0;
                for slug in [
                    "goshnar_s_cruelty",
                    "goshnar_s_megalomania_green",
                    "goshnar_s_megalomania_purple",
                    "goshnar_s_megalomania_blue",
                    "omrafir",
                ] {
                    let key = format!("oteryn:creature.{slug}");
                    let record = native
                        .creature_profiles()
                        .records
                        .iter()
                        .find(|record| record.profile.target.key == key)
                        .ok_or("actual source creature")?;
                    let restored_behavior = native
                        .soul_war_source_attacks(&record.profile.target)
                        .map(|source| source.behavior().clone())
                        .or_else(|| {
                            native
                                .omrafir_source_attacks(&record.profile.target)
                                .map(|source| source.behavior().clone())
                        })
                        .ok_or("actual sealed source overlay")?;
                    let definitions = record
                        .attack_definitions
                        .as_ref()
                        .ok_or("actual native closure")?;
                    let crate::content::ProjectV2AuthoringProfileData::Behavior(original) =
                        &record.behavior.as_ref().ok_or("actual behavior")?.data
                    else {
                        return Err("behavior family".into());
                    };
                    let profiles = native_source_profiles(&native, record, true)
                        .ok_or("current source constructor profiles")?;
                    let mut found = false;
                    for (before_index, entry) in original.attacks.iter().enumerate() {
                        let Some(source_index) = restored_behavior
                            .attacks
                            .iter()
                            .position(|restored| restored == entry)
                        else {
                            return Err("source slot disappeared".into());
                        };
                        // Cruelty inserts at the END: its five original slots
                        // remain in place. Green/Purple/Blue have real shifted
                        // originals and exercise the displaced-index regression.
                        if source_index == before_index && slug != "goshnar_s_cruelty" {
                            continue;
                        }
                        if let Ok(before) = SpellSource::from_native(
                            &record.profile.target,
                            before_index,
                            &definitions.records,
                            &definitions.profiles,
                            native.source_digest(),
                        ) {
                            let after = SpellSource::from_native(
                                &record.profile.target,
                                source_index,
                                &definitions.records,
                                &profiles,
                                native.source_digest(),
                            )
                            .map_err(|error| {
                                format!("displaced original {slug} {source_index}: {error:?}")
                            })?;
                            assert_eq!(
                                after.ability, before.ability,
                                "restored source index must retain original executable ability"
                            );
                            assert_eq!(
                                after.entry_index, source_index,
                                "retain actual source index for RNG, occurrence and replay"
                            );
                            assert_eq!(
                                (after.minimum, after.maximum, after.element, after.area),
                                (before.minimum, before.maximum, before.element, before.area)
                            );
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        return Err(format!(
                            "no retained original damage spell after restored {slug} slot"
                        ));
                    }
                    checked += 1;
                }
                assert_eq!(checked, 5);
                Ok(())
            })?
            .join()
            .map_err(|_| "source constructor test thread panicked")??;
        Ok(())
    }
}
