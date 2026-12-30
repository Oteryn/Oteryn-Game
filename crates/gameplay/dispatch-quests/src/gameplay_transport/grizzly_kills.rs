//! Mirror of `gameplay_transport::grizzly_kills` in `oteryn-gameplay-dispatch`.

use crate::durability::DurabilityError;
use crate::durability::character_progression::{
    CharacterProgressionError, ExperienceRewardOccurrence,
};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, PartySnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::{
    EncounterCredit, FrozenGrizzlyDeath, NativeCounterCapture, Recipient, TaskSnapshot,
    participants,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    KillSettlementQueue, PendingKillSettlement, SettleReport, progression_failure,
};
use oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction;
use oteryn_gameplay_quests::quest::{death_objectives, grizzly_adams as quest};
use std::sync::{Arc, OnceLock};
pub mod encounters;
pub mod guardians;
pub mod native_goals;

pub fn capture_native(
    catalogue: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
    tracks: &std::collections::BTreeMap<String, i64>,
) -> Vec<NativeCounterCapture> {
    use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
    use oteryn_gameplay_quests::quest::native_kills;
    let mut active = native_kills::active_for(catalogue, tracks);
    // Only the killer is capped. A peer at the cap can still receive the killer's value.
    if tracks
        .get(native_kills::ORGANISMS)
        .is_some_and(|value| *value >= 50)
    {
        active.extend(
            native_kills::COUNTERS
                .iter()
                .filter(|counter| {
                    counter.track == native_kills::ORGANISMS && tracks.get(counter.gate) == Some(&1)
                })
                .map(|counter| counter.transition.to_owned()),
        );
    }
    let active = active.into_iter().map(|key| (key, true));
    // A cleared, repeatable room still needs a fenced roster for its next visit.
    // The capped counter is admission evidence only.
    let value = |key: &str| {
        catalogue
            .track(key)
            .map(|track| tracks.get(key).copied().unwrap_or(track.initial))
    };
    let cleared = catalogue
        .authored_bindings()
        .into_iter()
        .flat_map(|bindings| &bindings.quests)
        .flat_map(|quest| &quest.stages)
        .filter_map(|stage| {
            let Trigger::Kill { counter } = &stage.trigger else {
                return None;
            };
            (counter.encounter_source.is_some()
                && value(&counter.gate) == Some(counter.gate_value)
                && value(&counter.track) == Some(counter.maximum))
            .then(|| (counter.key.clone(), false))
        });
    active
        .chain(cleared)
        .filter_map(|(key, creditable)| {
            let counter = native_kills::counter_for(catalogue, &key)?;
            let definition_hash = if native_kills::counter(&key).is_some() {
                None
            } else {
                Some(catalogue.definition_hash(counter.quest)?)
            };
            let raid_required = catalogue
                .transition(&key)
                .and_then(|transition| transition.world_change.as_deref())
                .is_some_and(|key| key.starts_with("raid:"));
            Some(NativeCounterCapture {
                transition: key,
                creature: counter.creature.into(),
                definition_hash,
                death_area: counter.death_area,
                encounter_source: counter.encounter_source.map(str::to_owned),
                creditable,
                raid_required,
                outfit_reward: counter.outfit_reward.cloned(),
                prerequisite_checkpoint: counter.prerequisite_checkpoint,
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn freeze_at(
    source: Option<PartySnapshot>,
    principal: [u8; 16],
    principal_present: bool,
    creature: &str,
    corpse: Option<crate::foundation::MovementLocalPosition>,
    hunt_at: Option<i64>,
    raid: Option<oteryn_gameplay_entities::RaidSpawnIdentity>,
    snapshots: &[TaskSnapshot],
    guardian_terminal: Option<&str>,
) -> FrozenGrizzlyDeath {
    let death_position =
        corpse.map(|position| [position.x, position.y, i32::from(position.floor).abs()]);
    if !principal_present {
        return FrozenGrizzlyDeath::default();
    }
    let Some(source) = source else {
        return FrozenGrizzlyDeath::default();
    };
    let Some(members) = participants(&source, principal) else {
        return FrozenGrizzlyDeath::default();
    };
    let Ok(catalogue) = quest::catalogue() else {
        return FrozenGrizzlyDeath::default();
    };
    let boss = catalogue.bosses.iter().find(|boss| {
        boss.creature_key == creature || boss.creature_name.eq_ignore_ascii_case(creature)
    });
    let mut recipients = Vec::new();
    let mut native = Vec::new();
    let native_source = Arc::new(source.clone());
    let objectives = death_objectives::load().unwrap_or_default();
    // Keep invitation order for ordinary party rewards. Hunts also capture live
    // candidates missed by a stale party view. SQL decides their membership.
    let cached = members
        .iter()
        .filter_map(|id| snapshots.iter().find(|s| s.character == *id));
    let others = snapshots
        .iter()
        .filter(|s| hunt_at.is_some() && !members.contains(&s.character));
    for (snapshot, cached_member) in cached.map(|s| (s, true)).chain(others.map(|s| (s, false))) {
        let character = snapshot.character;
        if snapshot.observed_revision == 0 || snapshot.active_tasks.len() > quest::ACTIVE_TASK_LIMIT
        {
            continue;
        }
        for counter in &snapshot.native_counters {
            let spike =
                oteryn_gameplay_quests::quest::kill_objectives::party_hunt(&counter.transition);
            let hunt = oteryn_gameplay_quests::quest::native_kills::credits_party_at_death(
                &counter.transition,
            );
            if (cached_member || (hunt && hunt_at.is_some()))
                && counter.creature == creature
                && counter.encounter_source.is_none()
                && spike.map_or_else(
                    || {
                        oteryn_gameplay_quests::quest::native_kills::death_position_matches(
                            &counter.transition,
                            counter.death_area,
                            death_position,
                        )
                    },
                    |hunt| corpse.is_some_and(|at| hunt.contains(at.x, at.y, at.floor)),
                )
            {
                use crate::durability::quest_state::native_kills::NativeDeathSource;
                let mut death_source = NativeDeathSource::Party(Arc::clone(&native_source));
                if oteryn_gameplay_quests::quest::native_kills::organisms_task(&counter.transition)
                {
                    let Some(killer) = snapshots
                        .iter()
                        .find(|snap| snap.character == principal && snap.observed_revision > 0)
                    else {
                        continue;
                    };
                    if !(0..50).contains(&killer.organisms) {
                        continue;
                    }
                    if character != principal {
                        let killer_on_task = killer
                            .native_counters
                            .iter()
                            .any(|k| k.transition == counter.transition);
                        death_source = NativeDeathSource::OrganismsPeer {
                            party: Arc::clone(&native_source),
                            uncredited_killer_value: (!killer_on_task)
                                .then_some(killer.organisms + 1),
                        };
                    }
                }
                if spike.is_some() || counter.death_area.is_some() {
                    let Some(at) = corpse.and_then(
                        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native,
                    ) else {
                        continue;
                    };
                    death_source = NativeDeathSource::PositionedParty {
                        source: Arc::clone(&native_source),
                        position: (at.x, at.y, at.floor),
                        hunt_at: hunt_at.filter(|_| hunt),
                        spawn_cohort: None,
                        reset_spawn: None,
                    };
                }
                if counter.raid_required {
                    let Some(raid) = raid else { continue };
                    death_source = NativeDeathSource::RaidParty {
                        party: Arc::clone(&native_source),
                        firing: raid.firing_id,
                        creature: crate::durability::raid_runner::RaidCreatureIdentity {
                            wave: raid.wave,
                            entry: raid.entry,
                            index: raid.index,
                        },
                    };
                }
                native.push(
                    oteryn_gameplay_dispatch_core::gameplay_transport::quest_kills::Recipient {
                        actor: snapshot.actor,
                        session: snapshot.session,
                        character,
                        lease_generation: snapshot.lease_generation,
                        death: crate::durability::quest_state::native_kills::NativeQuestDeath {
                            transition: counter.transition.clone(),
                            definition_hash: counter.definition_hash,
                            creature: creature.into(),
                            observed_revision: snapshot.observed_revision,
                            source: death_source,
                        },
                    },
                );
            }
        }
        let mut actions: Vec<_> = snapshot
            .active_tasks
            .iter()
            .filter(|_| cached_member)
            .filter_map(|id| {
                let task = quest::task(*id)?;
                task.creatures
                    .iter()
                    .any(|member| member.matches(creature))
                    .then(|| GrizzlyAction::KillCreature {
                        task_id: *id,
                        creature: creature.to_owned(),
                        observed_revision: snapshot.observed_revision,
                    })
            })
            .collect();
        // The donor boss event counts even before the player has joined the task.
        if let Some(boss) = boss.filter(|_| cached_member) {
            actions.push(GrizzlyAction::BossKill {
                boss_id: boss.id,
                observed_revision: snapshot.observed_revision,
            });
        }
        let objective_actions: Vec<_> = objectives
            .iter()
            .filter(|objective| {
                (character == principal || (source.party_id.is_some() && objective.party_credit))
                    && !death_objectives::is_grave_boss(&objective.key)
                    && (objective.guardian_phase().is_none()
                        || guardian_terminal == Some(objective.key.as_str()))
                    && snapshot.objective_keys.contains(&objective.key)
                    && corpse.is_some_and(|position| {
                        objective.matches(creature, position.x, position.y, position.floor)
                    })
            })
            .map(|objective| objective.key.clone())
            .collect();
        if !actions.is_empty() || !objective_actions.is_empty() {
            recipients.push(Recipient {
                actor: snapshot.actor,
                session: snapshot.session,
                character,
                lease_generation: snapshot.lease_generation,
                actions,
                objective_actions,
            });
        }
    }
    if CREDIT.principal_first.contains(&creature) {
        native.sort_by_key(|recipient| recipient.character != principal);
    }
    FrozenGrizzlyDeath {
        source: Some(source),
        recipients,
        native,
        sequence_terminal: false,
        source_party_at_death: None,
        spike_feedback: OnceLock::new(),
        highest_experience: OnceLock::new(),
        source_party: OnceLock::new(),
        native_goals: None,
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn freeze(
    source: Option<PartySnapshot>,
    principal: [u8; 16],
    present: bool,
    creature: &str,
    snapshots: &[TaskSnapshot],
) -> FrozenGrizzlyDeath {
    freeze_at(
        source, principal, present, creature, None, None, None, snapshots, None,
    )
}

/// Membership in the pinned Grizzly catalogue permits capture only, never a reward
/// amount or a recipient. The native lethal facts and frozen live task runs still
/// decide eligibility, and the fenced quest writer remains the sole value owner.
pub fn tracks_native_creature(queue: &KillSettlementQueue, creature: &str) -> bool {
    oteryn_gameplay_quests::quest::native_kills::tracks_creature(creature)
        || queue.1.lock().is_ok_and(|cache| {
            cache.sessions.iter().any(|snapshot| {
                snapshot
                    .native_counters
                    .iter()
                    .any(|counter| counter.creature == creature)
            })
        })
}

pub fn tracks_creature(creature: &str) -> bool {
    crate::gameplay_transport::grizzly_kills::native_goals::tracks_creature(creature)
        || oteryn_gameplay_quests::quest::death_objectives::load().is_ok_and(|objectives| {
            objectives
                .iter()
                .any(|objective| objective.creature == creature)
        })
        || quest::catalogue().is_ok_and(|catalogue| {
            catalogue.bosses.iter().any(|boss| {
                boss.creature_key == creature || boss.creature_name.eq_ignore_ascii_case(creature)
            }) || catalogue
                .tasks
                .iter()
                .any(|task| task.creatures.iter().any(|member| member.matches(creature)))
        })
}

/// Runs synchronously under the lethal turn's runtime and attack guards. The existing
/// kill queue owns acceptance, replay, capacity, release handshakes and draining.
pub fn capture(
    runtime: &mut ChannelRuntimeV1,
    queue: &KillSettlementQueue,
    entry: &mut PendingKillSettlement,
    lethal_unix_micros: Option<i64>,
    room_source: Option<&str>,
) {
    let Ok(mut cache) = queue.1.lock() else {
        return;
    };
    cache
        .deaths
        .retain(|(target, _, _)| runtime.retains_corpse_projection(*target));
    cache.sessions.retain(|snapshot| {
        runtime
            .player_control_facts(snapshot.actor, snapshot.session)
            .is_ok()
    });
    if !runtime.retains_corpse_projection(entry.target) {
        return;
    }
    for run in &mut cache.encounters {
        let _ = run.roster.record_death(entry.facts.death);
    }
    let principal = entry.facts.principal;
    // Gone and untracked contributors make the ordinary queue use a lethal-hit fallback.
    // Crystal functions.lua:1064-1072 requires a present most-damage player; neither
    // ordinary fallback supplies that Grizzly predecessor.
    let original_principal_present = runtime
        .borrow_combat_death()
        .top_damage_contributor(entry.target)
        .is_ok_and(|top| {
            top.present().is_some_and(|winner| {
                winner.character == principal.character
                    && winner.session == principal.session
                    && winner.lease_generation == principal.lease_generation
                    && winner.actor == principal.actor
            })
        });
    let principal_present = original_principal_present
        && runtime
            .bound_attacker_lease(principal.actor, principal.session)
            .is_ok_and(|lease| {
                lease.character_id() == principal.character
                    && lease.generation() == principal.lease_generation
            });
    let source = match runtime.herald_periodic_parties(entry.target) {
        Some(views) => views
            .iter()
            .find(|party| party.character == *principal.character.as_bytes()),
        None => runtime
            .cached_world_party(principal.actor, principal.session)
            .ok()
            .flatten(),
    }
    .filter(|source| source.world == *runtime.binding().world_id().as_bytes())
    .cloned();
    let guardian_terminal = cache
        .guardians
        .iter()
        .find_map(|slot| slot.terminal_credit(runtime, entry.target))
        .map(str::to_owned);
    entry.grizzly = Some(
        cache.remember(entry.target, entry.facts.occurrence, |cache| {
            let live: Vec<_> = cache.sessions
                .iter()
                .filter(|snapshot| {
                    runtime
                        .bound_attacker_lease(snapshot.actor, snapshot.session)
                        .is_ok_and(|lease| {
                            lease.character_id().as_bytes() == &snapshot.character
                                && lease.generation() == snapshot.lease_generation
                        })
                })
                .cloned()
                .collect();
            let mut frozen = freeze_at(
                source,
                *principal.character.as_bytes(),
                principal_present,
                &entry.creature,
                Some(entry.facts.corpse),
                lethal_unix_micros,
                runtime.raid_identity_for_actor_including_dead(entry.target).ok().flatten(),
                &live,
                guardian_terminal.as_deref(),
            );
            let corpse = entry.facts.corpse;
            let position = [corpse.x, corpse.y, i32::from(corpse.floor).abs()];
            frozen.native.retain_mut(|recipient| {
                let counter = live.iter()
                    .find(|snapshot| snapshot.session == recipient.session)
                    .and_then(|snapshot| snapshot.native_counters.iter()
                        .find(|counter| counter.transition == recipient.death.transition));
                let Some(counter) = counter else { return true; };
                if counter.outfit_reward.is_none() && !counter.prerequisite_checkpoint {
                    return true;
                }
                if counter.death_area.is_some_and(|area| {
                    !runtime.read_actor_position(recipient.actor).is_ok_and(|position| {
                        let at = position.position();
                        area.contains([at.x, at.y, i32::from(at.floor).abs()])
                    })
                }) {
                    return false;
                }
                use crate::durability::quest_state::native_kills::NativeDeathSource; use crate::durability::quest_state::native_kills::QualifiedDeath;
                // A counter with a death area arrives with its position; the area was checked above.
                let (NativeDeathSource::Party(party)
                | NativeDeathSource::PositionedParty { source: party, hunt_at: None, .. }) =
                    &recipient.death.source
                else {
                    return false;
                };
                let equipment = cache.equipment.get(&recipient.session)
                    .filter(|(actor, equipment)| *actor == recipient.actor
                        && equipment.character == recipient.character
                        && equipment.content_digest == runtime.content_pin().server_artifact_digest())
                    .map(|(_, equipment)| equipment);
                let Some(qualified) = QualifiedDeath::capture(
                    Arc::clone(party), entry.facts.death, position, counter.outfit_reward.as_ref(), equipment,
                ) else { return false; };
                recipient.death.source = NativeDeathSource::QualifiedParty(qualified);
                true
            });
            frozen.source_party_at_death = frozen.source.as_ref().and_then(|party| {
                Some(crate::durability::world_party::SourceDeathParty {
                    id: party.party_id?,
                    observed_revision: party.revision?,
                    shared_xp_enabled: party.shared_xp_enabled,
                    captured_at_unix_micros: lethal_unix_micros?,
                })
            });
            if matches!(entry.facts.death.runtime_scope(), crate::foundation::RuntimeScopeRefV1::Instance { .. }) {
                for recipient in &mut frozen.native {
                    if recipient.death.transition != "oteryn:quest-transition/native-kills/first-dragon-selected" { continue; }
                    let crate::durability::quest_state::native_kills::NativeDeathSource::Party(party) = &recipient.death.source else { continue; };
                    recipient.death.source = crate::durability::quest_state::native_kills::NativeDeathSource::InstanceBoss {
                        party: Arc::clone(party), death: entry.facts.death,
                        died_at_unix_ms: entry.facts.died_at_unix_ms,
                    };
                }
            }
            let map_position = |at: crate::foundation::MovementLocalPosition| {
                Some((
                    u16::try_from(at.x).ok()?,
                    u16::try_from(at.y).ok()?,
                    i8::try_from(at.floor.checked_neg()?).ok()?,
                ))
            };
            let origin = runtime
                .read_actor_position(entry.target)
                .ok()
                .and_then(|facts| map_position(facts.position()));
            frozen.native.retain_mut(|recipient| {
                if !oteryn_gameplay_quests::quest::world_change_journals::requires_death_position(
                    &recipient.death.transition,
                ) {
                    return true;
                }
                use oteryn_gameplay_quests::quest::world_change_journals;
                let (position, spawn_cohort) = if let Some(required) =
                    world_change_journals::required_spawn_cohort(&recipient.death.transition)
                {
                    let Some((key, _, home)) = runtime.world_spawn_cohort(entry.target) else {
                        return false;
                    };
                    if key != required {
                        return false;
                    }
                    (map_position(home), Some(required))
                } else {
                    (origin, None)
                };
                if !world_change_journals::admits_position(&recipient.death.transition, position) {
                    return false;
                }
                use crate::durability::quest_state::native_kills::NativeDeathSource;
                let (NativeDeathSource::Party(source), Some(position)) =
                    (&recipient.death.source, position)
                else {
                    return false;
                };
                recipient.death.source = NativeDeathSource::PositionedParty {
                    source: Arc::clone(source),
                    position,
                    hunt_at: lethal_unix_micros.filter(|_| oteryn_gameplay_quests::quest::native_kills::credits_party_at_death(&recipient.death.transition)),
                    spawn_cohort,
                    reset_spawn: if oteryn_gameplay_quests::quest::world_change_journals::counter_reset_gate(
                        &recipient.death.transition,
                    ).is_some() {
                        let Some((epoch, _)) = runtime.world_change_cycles() else {
                            return false;
                        };
                        let Some(home) = runtime.creature_death_spawn_cell(entry.target) else {
                            return false;
                        };
                        Some((*epoch, (home.x, home.y, home.floor)))
                    } else {
                        None
                    },
                };
                true
            });
            frozen.native.extend(crate::gameplay_transport::quest_batch3_c::capture(
                runtime,
                entry,
                principal_present,
                room_source,
                live.iter().map(|snapshot| crate::gameplay_transport::quest_batch3_c::Snapshot {
                    actor: snapshot.actor,
                    session: snapshot.session,
                    character: snapshot.character,
                    lease_generation: snapshot.lease_generation,
                    observed_revision: snapshot.observed_revision,
                    objectives: snapshot.source_objectives.clone(),
                }),
            ));
                frozen.native.extend(crate::gameplay_transport::grizzly_kills::encounters::capture(
                    runtime,
                    entry,
                    &live,
                    &cache.encounters,
                    principal_present,
                ));
            frozen.native_goals = crate::gameplay_transport::grizzly_kills::native_goals::freeze(runtime, entry, principal_present, &live);
            frozen
        }),
    );
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// A single installation follows every successful or failed quest copy refresh. No
    /// database await holds these guards; a task must be visible before a later death can
    /// capture it. The durable owner also rejects a task run restarted after this revision.
    pub async fn refresh_grizzly_kill_snapshot(&self, session: GameSessionId) {
        let (runtime, attack) = self.quest_turn_with(&self.states.attack).await;
        self.refresh_grizzly_kill_snapshot_in_runtime(&runtime, session, attack.kills());
    }

    /// Publish capture eligibility while the callback already holds the runtime owner.
    pub fn refresh_grizzly_kill_snapshot_in_runtime(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        queue: &KillSettlementQueue,
    ) {
        let (snapshot, hit_snapshot) = self.grizzly_kill_snapshots_in_turn(runtime, session);
        let Ok(mut cache) = queue.1.lock() else {
            return;
        };
        if !cache.hits.install(runtime, session, hit_snapshot) {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "quest_hit_snapshot_capacity_refused",
            );
        }
        cache.sessions.retain(|snapshot| {
            snapshot.session != session
                && runtime
                    .player_control_facts(snapshot.actor, snapshot.session)
                    .is_ok()
        });
        if let Some(snapshot) = snapshot {
            cache.sessions.push(snapshot);
        }
    }

    pub fn grizzly_kill_snapshots_in_turn(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
    ) -> (
        Option<TaskSnapshot>,
        Option<oteryn_gameplay_dispatch_core::gameplay_transport::quest_hits::queue::Snapshot>,
    ) {
        let snapshot = {
            let sessions = self.states.quest_sessions.lock().ok();
            sessions
                .as_ref()
                .and_then(|sessions| sessions.get(&session))
                .and_then(|entry| entry.copy.as_ref())
                .and_then(|copy| {
                    let revision = copy.character_revision()?.get();
                    let catalogue = self.quest_catalogue.as_deref()?;
                    let tracks = copy.read_tracks(catalogue)?;
                    let active_tasks = quest::started_tasks(&tracks);
                    if active_tasks.len() > quest::ACTIVE_TASK_LIMIT {
                        return None;
                    }
                    let actor = runtime
                        .positioned_player_census()
                        .ok()?
                        .into_iter()
                        .find(|(_, _, observed)| *observed == session)?
                        .0;
                    let lease = runtime.bound_attacker_lease(actor, session).ok()?;
                    let hit_snapshot = self.quest_catalogue.as_ref().and_then(|catalogue| {
                        oteryn_gameplay_dispatch_core::gameplay_transport::quest_hits::queue::Snapshot::new(
                            Arc::clone(catalogue),
                            actor,
                            session,
                            lease,
                            revision,
                            &tracks,
                        )
                    });
                    Some((
                        TaskSnapshot {
                            actor,
                            session,
                            character: *lease.character_id().as_bytes(),
                            lease_generation: lease.generation(),
                            observed_revision: revision,
                            organisms: tracks
                                .get(oteryn_gameplay_quests::quest::native_kills::ORGANISMS)
                                .copied()
                                .unwrap_or(0),
                            active_tasks,
                            native_counters: self
                                .quest_catalogue
                                .as_deref()
                                .map(|catalogue| capture_native(catalogue, &tracks))
                                .unwrap_or_default(),
                            active_goals: crate::gameplay_transport::grizzly_kills::native_goals::active(&tracks),
                            objective_keys: oteryn_gameplay_quests::quest::death_objectives::load()
                                .ok()
                                .into_iter()
                                .flatten()
                                .filter(|objective| objective.active(&tracks))
                                .map(|objective| objective.key.clone())
                                .collect(),
                            source_objectives: oteryn_gameplay_quests::quest::source_deaths::active_with_storage(
                                &tracks, copy.tracks(),
                            ),
                        },
                        hit_snapshot,
                    ))
                })
        };
        let (snapshot, hit_snapshot) = match snapshot {
            Some((snapshot, hit_snapshot)) => (Some(snapshot), hit_snapshot),
            None => (None, None),
        };
        (snapshot, hit_snapshot)
    }

    /// The quest callback already holds the Channel turn; never reacquire runtime here.
    pub fn refresh_grizzly_kill_snapshot_in_turn(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
    ) -> bool {
        let (snapshot, hit_snapshot) = self.grizzly_kill_snapshots_in_turn(runtime, session);
        let Some(snapshot) = snapshot else {
            return false;
        };
        let Ok(attack) = self.states.attack.try_lock() else {
            return false;
        };
        let Ok(mut cache) = attack.kills().1.lock() else {
            return false;
        };
        if !cache.hits.install(runtime, session, hit_snapshot) {
            return false;
        }
        cache.sessions.retain(|old| {
            old.session != session && runtime.player_control_facts(old.actor, old.session).is_ok()
        });
        cache.sessions.push(snapshot);
        true
    }

    pub async fn credit_grizzly_death(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<(), DurabilityError> {
        let Some(frozen) = &entry.grizzly else {
            return Ok(());
        };
        let (Some(source), Some(catalogue)) = (&frozen.source, &self.quest_catalogue) else {
            return Ok(());
        };
        let Ok(occurrence) = ExperienceRewardOccurrence::from_bytes(entry.facts.occurrence) else {
            return Ok(());
        };
        let cause = QuestCause::CreatureDeath(occurrence);
        let principal = entry.facts.principal.character;
        if frozen
            .recipients
            .iter()
            .any(|r| &r.character != principal.as_bytes() && !r.objective_actions.is_empty())
        {
            crate::gameplay_transport::quest_kills::resolve_source_party(self, entry, frozen)
                .await?;
        }
        for recipient in &frozen.recipients {
            let Some(fence) = self.current_quest_fence_durable(recipient.session).await? else {
                continue;
            };
            if fence.character_id.as_bytes() != &recipient.character
                || fence.game_session_id != recipient.session
                || fence.character_lease_generation != recipient.lease_generation
            {
                continue;
            }
            {
                let runtime = self.runtime.lock().await;
                if runtime.owner_fence().is_err()
                    || !runtime
                        .bound_attacker_lease(recipient.actor, recipient.session)
                        .is_ok_and(|lease| {
                            lease.character_id().as_bytes() == &recipient.character
                                && lease.generation() == recipient.lease_generation
                        })
                {
                    continue;
                }
            }
            // The writer independently checks the live generation fence, native party
            // id/revision and the task-start receipt under its existing SQL owners.
            let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
            let mut changed = false;
            for action in &recipient.actions {
                let outcome = slot
                    .commit_grizzly_kill(
                        self.root,
                        self.character,
                        self.holder,
                        fence,
                        cause,
                        action.clone(),
                        Arc::clone(catalogue),
                        source.clone(),
                    )
                    .await;
                match outcome {
                    Ok(
                        QuestTransitionOutcome::Committed(_)
                        | QuestTransitionOutcome::AlreadyCommitted(_),
                    ) => {
                        changed = true;
                    }
                    Ok(
                        QuestTransitionOutcome::Refused(_)
                        | QuestTransitionOutcome::ObligationClosed,
                    ) => {}
                    Err(
                        error @ (CharacterProgressionError::Unavailable(_)
                        | CharacterProgressionError::CharacterRevisionMismatch),
                    ) => {
                        self.schedule_quest_refresh(recipient.session);
                        return Err(progression_failure(error));
                    }
                    Err(error) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                            "grizzly_kill_refused reason={error:?}"
                        ))
                    }
                }
            }
            for transition in &recipient.objective_actions {
                if !frozen.admits_objective(principal.as_bytes(), &recipient.character) {
                    continue;
                }
                let outcome = slot
                    .commit_quest_transition_with_admission(
                        self.root,
                        self.character,
                        self.holder,
                        fence,
                        crate::durability::quest_state::QuestTransitionRequest {
                            transition_key: transition.clone(),
                            cause,
                        },
                        Arc::clone(catalogue),
                        &self.premium_coordinator,
                    )
                    .await;
                match outcome {
                    Ok(
                        QuestTransitionOutcome::Committed(_)
                        | QuestTransitionOutcome::AlreadyCommitted(_),
                    ) => changed = true,
                    Ok(_) => {}
                    Err(
                        error @ (CharacterProgressionError::Unavailable(_)
                        | CharacterProgressionError::CharacterRevisionMismatch),
                    ) => {
                        self.schedule_quest_refresh(recipient.session);
                        return Err(progression_failure(error));
                    }
                    Err(error) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                            "quest_death_refused reason={error:?}"
                        ))
                    }
                }
            }
            drop(slot);
            if changed {
                self.refresh_quest_session(recipient.session, false).await;
            }
        }
        Ok(())
    }
}

/// Keep unavailable quest writes on the existing kill retry path.
pub async fn settle(
    admission: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    entry: &PendingKillSettlement,
    ordinary: impl std::future::Future<Output = Result<SettleReport, DurabilityError>>,
) -> Result<SettleReport, DurabilityError> {
    crate::gameplay_transport::quest_kills::settle(admission, entry).await?;
    if entry
        .grizzly
        .as_ref()
        .is_some_and(|frozen| frozen.sequence_terminal)
    {
        let Ok(states) = admission.states.spell_states.try_lock() else {
            return Ok(SettleReport {
                verdict: oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::SettleVerdict::Retry,
                no_progression: false,
            });
        };
        states
            .encounter_phases
            .finish_sequence_death(entry.target, entry.facts.death, true);
        states.owner_wake.notify_one();
    }
    admission.credit_grizzly_death(entry).await?;
    ordinary.await
}

pub fn capture_encounter_admission(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    players: &[(ExactActorRef, GameSessionId)],
) -> Result<Vec<EncounterCredit>, crate::foundation::CarrierError> {
    use crate::foundation::CarrierError;
    owner
        .quest_catalogue
        .as_deref()
        .ok_or(CarrierError::PlanConflict)?;
    let sessions = owner
        .states
        .quest_sessions
        .lock()
        .map_err(|_| CarrierError::PlanConflict)?;
    let mut credits = Vec::new();
    credits
        .try_reserve(players.len())
        .map_err(|_| CarrierError::AllocationFailed)?;
    for &(actor, session) in players {
        let lease = runtime.bound_attacker_lease(actor, session)?;
        let copy = sessions
            .get(&session)
            .and_then(|s| s.copy.as_ref())
            .ok_or(CarrierError::PlanConflict)?;
        let revision = copy
            .character_revision()
            .ok_or(CarrierError::PlanConflict)?
            .get();
        let source = runtime
            .cached_world_party(actor, session)?
            .filter(|s| {
                s.character == *lease.character_id().as_bytes()
                    && s.world == *runtime.binding().world_id().as_bytes()
                    && s.is_well_formed()
            })
            .cloned()
            .ok_or(CarrierError::PlanConflict)?;
        credits.push(EncounterCredit {
            actor,
            session,
            character: *lease.character_id().as_bytes(),
            lease_generation: lease.generation(),
            observed_revision: revision,
            counters: oteryn_gameplay_quests::quest::native_kills::active_encounter(copy.tracks()),
            source,
        });
    }
    Ok(credits)
}

pub fn retain_library_room_credit(
    entry: &mut PendingKillSettlement,
    admitted: &[(ExactActorRef, GameSessionId)],
) {
    if let Some(frozen) = &mut entry.grizzly {
        Arc::make_mut(frozen).native.retain(|recipient| {
            !recipient
                .death
                .transition
                .starts_with("oteryn:quest-transition/secret-library/")
                || admitted.contains(&(recipient.actor, recipient.session))
        });
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreditContent {
    #[serde(borrow)]
    pub principal_first: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static CREDIT: std::sync::LazyLock<CreditContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/kill-credit.json"
    ))
    .expect("invalid quests/kill-credit content")
});

#[test]
pub fn load_credit_content() {
    assert!(!CREDIT.principal_first.is_empty());
}
