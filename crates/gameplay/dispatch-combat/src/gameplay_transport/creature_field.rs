//! Field entry and residual ticks use the actual native creature store/HP owner.

use crate::durability::DurabilityError;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_entities::carrier::runtime_actor_periodic::CreatureFieldEntry;
use oteryn_gameplay_foundation::foundation::condition::{
    ConditionDefinition, ConditionLineage, TickFacts,
};
use sha2::{Digest, Sha256};

/// Removes a summon that a tick killed: Crystal gives it no body and nobody a reward. The death of
/// a familiar waits for its own owner.
pub fn remove_dead_summon(runtime: &mut ChannelRuntimeV1, actor: crate::foundation::ExactActorRef) {
    let Ok(dead) = runtime.companion_snapshot_including_dead(actor) else {
        return;
    };
    let Some(master) = dead
        .state
        .master
        .filter(|_| !dead.state.policy.is_familiar && dead.health <= 0)
    else {
        return;
    };
    // Refused while its master has left: the end of the master removes it.
    let _ = runtime.despawn_companion(master.actor, master.session, &dead);
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    #[allow(
        clippy::too_many_arguments,
        reason = "the monster cycle passes its current owner guards"
    )]
    pub async fn tick_creature_fields(
        &self,
        map: &mut crate::movement::monster_map::CurrentMonsterMap<'_, '_>,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates,
        native: &crate::content::native_gameplay::NativeGameplayState,
        now: u64,
        native_health_names: &oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesData,
    ) -> Result<(), DurabilityError> {
        native_health_names
            .validate_frame(runtime)
            .map_err(|_| DurabilityError::Unavailable)?;
        let mut plans = Vec::new();
        let mut ordered_turns = Vec::new();
        let mut empty_turns = 0_u64;
        let mut source_players = Vec::new();

        // The periodic owner refuses encounter-hooked and spell-reserved actors.
        // Exclude them before asking the map for candidate cells.
        let creatures = runtime.creature_periodic_census(now);
        let candidates = map
            .creature_field_candidates(runtime, &creatures)
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
        // Passive source creatures are outside the AI table, but still own field conditions.
        let positions = creatures
            .iter()
            .zip(&candidates)
            .filter_map(|(visible, candidate)| candidate.then_some(visible.position))
            .collect::<Vec<_>>();
        if !positions.is_empty() {
            map.prefetch_empty_tiles(runtime, &positions)
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
        }
        for (visible, candidate) in creatures.into_iter().zip(candidates) {
            if !candidate {
                // Nothing on this creature or its cell can change in this pass.
                empty_turns += u64::from(visible.accepts_time);
                continue;
            }
            let Ok(snapshot) = runtime.companion_snapshot(visible.actor) else {
                continue;
            };
            let read = map
                .read_items(runtime, visible.position)
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
            let protection_zone = map
                .protection_zone(runtime, visible.position)
                .ok_or(DurabilityError::Unavailable)?;
            let mut entry = None;
            let mut standing = None;
            for item in &read.items {
                let policy = native
                    .item_policy(
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                    .ok_or(DurabilityError::Unavailable)?;
                let Some(recipe) = &policy.record().attributes.field_condition else {
                    continue;
                };
                standing = recipe.element().map_err(|_| DurabilityError::Unavailable)?;
                if let Some(values) = recipe
                    .condition_values()
                    .map_err(|_| DurabilityError::Unavailable)?
                    && !protection_zone
                {
                    let definition = ConditionDefinition::new(
                        &format!(
                            "native.field.{}",
                            policy.record().production_binding.external_id
                        ),
                        1,
                        values,
                    )
                    .ok_or(DurabilityError::Unavailable)?;
                    let source = item
                        .field_origin
                        .as_ref()
                        .and_then(|origin| {
                            states.actors.iter().find(|(actor, session, _)| {
                                actor.placement_identity() == origin.actor_placement_digest
                                    && *session.as_bytes() == origin.game_session_id
                            })
                        })
                        .filter(|(actor, session, _)| {
                            runtime.player_control_facts(*actor, *session).is_ok()
                        })
                        .map(|(actor, _, _)| *actor);
                    let lineage =
                        source
                            .and(item.field_origin.as_ref())
                            .map(|origin| ConditionLineage {
                                source_character: origin.character_id,
                                source_session: origin.game_session_id,
                                source_lease_generation: origin.character_lease_generation,
                                source_actor_placement: origin.actor_placement_digest,
                                source_scope_generation: origin.source_scope_generation,
                                source_content_digest: origin.content_digest,
                                source_catalog_digest: origin.catalog_digest,
                                source_creation_command: origin.creation_command_id,
                            });
                    let digest = Sha256::new()
                        .chain_update(visible.actor.placement_identity())
                        .chain_update(visible.revision.to_be_bytes())
                        .chain_update(item.item_instance_id)
                        .finalize();
                    let mut occurrence = [0; 16];
                    occurrence.copy_from_slice(&digest[..16]);
                    entry = Some(CreatureFieldEntry {
                        definition,
                        source,
                        lineage,
                        occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                            occurrence,
                        ),
                    });
                }
                break;
            }
            if !snapshot.state.conditions.accepts_time(now) {
                continue;
            }
            let facts = TickFacts {
                in_protection_zone: protection_zone,
                standing_on_field: standing,
            };
            // Preview only a cloned condition store. Actual due work is consumed
            // once by the existing canonical owner after all source reads finish.
            let due_sources = if snapshot.state.conditions.instances().is_empty() {
                Vec::new()
            } else {
                let mut preview = snapshot.state.conditions.clone();
                preview
                    .take_due(now, facts)
                    .into_iter()
                    .filter_map(|tick| tick.provenance.source)
                    .collect::<Vec<_>>()
            };
            // The periodic owner also refuses a live source whose own spell work is
            // still pending or reserved. Defer this creature to a later pass, with no
            // entry or tick written now, instead of failing every other creature.
            if due_sources
                .iter()
                .copied()
                .chain(entry.as_ref().and_then(|field| field.source))
                .any(|source| {
                    runtime.borrow_exact_actor_lookup().contains(source)
                        && (runtime.actor_spell_reserved(source)
                            || states.actors.iter().any(|(actor, session, _)| {
                                *actor == source
                                    && states.has_pending_spell_commit(*actor, *session)
                            }))
                })
            {
                continue;
            }
            if native
                .policies()
                .soul_war_health_policy(
                    &snapshot.state.policy.definition_key,
                    &snapshot.state.policy.definition_revision,
                )
                .is_some_and(|policy| {
                    matches!(policy.kind(),
                crate::content::native_soul_war_callbacks::SoulWarHealthCallbackKind::MirrorImage
                | crate::content::native_soul_war_callbacks::SoulWarHealthCallbackKind::FourthTaint)
                })
            {
                source_players.extend(due_sources);
                if let Some(source) = entry.as_ref().and_then(|field| field.source) {
                    source_players.push(source);
                }
            }
            ordered_turns.push((std::mem::take(&mut empty_turns), visible.actor));
            plans.push((entry, facts));
        }
        if let Some(active) = self.active_generation {
            let room = map.room();
            if let Some(facts) = map.facts() {
                crate::gameplay_transport::soul_war_callbacks::player_source::publish_condition_sources_from_facts(
                    facts,
                    active,
                    room,
                    runtime,
                    states,
                    &source_players,
                    now,
                )?;
            } else if let Some((tx, authority)) = map.scope_transaction() {
                crate::gameplay_transport::soul_war_callbacks::player_source::publish_condition_sources(
                    tx,
                    self.root,
                    authority,
                    active,
                    room,
                    runtime,
                    states,
                    &source_players,
                    now,
                )
                .await?;
            }
        }
        if !map.validate_transaction(runtime).await {
            return Err(DurabilityError::Unavailable);
        }
        let at = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now);
        let mut plans = plans.into_iter();
        // Preserve the shared ordinal at the point each original turn staged it.
        // Reserving all empty turns together would shift the intervening damage stamps.
        for (empty_before, actor) in ordered_turns {
            runtime
                .pass_empty_creature_periodic_turns(empty_before)
                .map_err(|_| DurabilityError::Unavailable)?;
            let (entry, facts) = plans.next().ok_or(DurabilityError::Unavailable)?;
            runtime
                .commit_creature_field_entry(actor, now, entry.as_ref())
                .map_err(|_| DurabilityError::Unavailable)?;
            // Missing names defer this creature's HP turn, leaving the entry installed.
            let Ok(observation) = native_health_names.observe(runtime, actor) else {
                continue;
            };
            let receipt = states
                .tick_source_creature_conditions_with_health_observations(
                    runtime,
                    actor,
                    facts,
                    at,
                    observation.as_slice(),
                )
                .map_err(|_| DurabilityError::Unavailable)?;
            attack.record_committed_creature_periodic_hits(
                runtime,
                states,
                &receipt,
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now),
            );
            if receipt.health_after == 0 {
                remove_dead_summon(runtime, actor);
            }
        }
        runtime
            .pass_empty_creature_periodic_turns(empty_turns)
            .map_err(|_| DurabilityError::Unavailable)?;
        Ok(())
    }
}
