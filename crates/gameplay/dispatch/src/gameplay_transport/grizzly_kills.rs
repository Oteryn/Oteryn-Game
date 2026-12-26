//! Grizzly and personal native-goal capture on the existing kill queue. The most-damage principal and
//! the task runs observed at death never change while a delayed settlement is retried.
//! Crystal 201189f `creaturescripts_monster_kill.lua:18-56`, `party.lua:129-139`.

use std::sync::{Arc, OnceLock};
mod encounters;
pub(super) use encounters::{KosheiVisitClaim, PreparedEncounter};
mod guardians;
pub(super) use guardians::note_projected_death as note_guardian_death;
pub(super) mod native_goals;

use oteryn_gameplay_quests::quest::{
    death_objectives,
    grizzly_adams::{self as quest, GrizzlyAction},
};

use super::{
    ComposedFreshAdmission,
    kill_reward::{KillSettlementQueue, PendingKillSettlement, SettleReport, progression_failure},
};
use crate::durability::{
    DurabilityError,
    character_equipment::EquipmentSnapshot,
    character_progression::{CharacterProgressionError, ExperienceRewardOccurrence},
    quest_state::{QuestCause, QuestTransitionOutcome},
};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, PartySnapshot};

/// A coherent quest snapshot is a capture predecessor, never write permission.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TaskSnapshot {
    actor: ExactActorRef,
    session: GameSessionId,
    character: [u8; 16],
    lease_generation: u64,
    observed_revision: u64,
    active_tasks: Vec<u8>,
    organisms: i64,
    native_counters: Vec<NativeCounterCapture>,
    source_objectives: Vec<&'static str>,
    active_goals: Vec<String>,
    objective_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NativeCounterCapture {
    transition: String,
    creature: String,
    definition_hash: Option<[u8; 32]>,
    death_area: Option<oteryn_gameplay_quests::quest::authored_bindings::kills::DeathArea>,
    encounter_source: Option<String>,
    creditable: bool,
    raid_required: bool,
    prerequisite_checkpoint: bool,
    outfit_reward:
        Option<oteryn_gameplay_quests::quest::authored_bindings::kills::KillOutfitReward>,
}

fn capture_native(
    catalogue: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
    tracks: &std::collections::BTreeMap<String, i64>,
) -> Vec<NativeCounterCapture> {
    use oteryn_gameplay_quests::quest::{authored_bindings::Trigger, native_kills};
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct Recipient {
    actor: ExactActorRef,
    session: GameSessionId,
    character: [u8; 16],
    lease_generation: u64,
    actions: Vec<GrizzlyAction>,
    objective_actions: Vec<String>,
}

/// At most 50 source-party recipients with three tasks and one boss action each,
/// plus one personal native principal with at most 16 goals. Retained by the queued death.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct FrozenGrizzlyDeath {
    source: Option<PartySnapshot>,
    recipients: Vec<Recipient>,
    pub(super) native: Vec<super::quest_kills::Recipient>,
    pub(super) sequence_terminal: bool,
    pub(super) source_party_at_death: Option<crate::durability::world_party::SourceDeathParty>,
    pub(super) spike_feedback: OnceLock<Vec<OnceLock<()>>>,
    pub(super) source_party: OnceLock<Vec<[u8; 16]>>,
    native_goals: Option<native_goals::Recipient>,
}

impl FrozenGrizzlyDeath {
    /// Only the captured loot principal's eligible objectives may select a corpse drop.
    fn admits_objective(&self, principal: &[u8; 16], recipient: &[u8; 16]) -> bool {
        recipient == principal
            || self
                .source_party
                .get()
                .is_some_and(|roster| roster.contains(recipient))
    }

    /// Whether a quest of somebody gets anything from this death. Every accepted death is
    /// captured, most of them with nothing in it.
    pub(super) fn has_credit(&self) -> bool {
        !self.recipients.is_empty()
            || !self.native.is_empty()
            || self.native_goals.is_some()
            || self.sequence_terminal
    }

    pub(super) fn loot_objectives(&self, principal: &[u8; 16]) -> Vec<&str> {
        self.recipients
            .iter()
            .filter(|recipient| &recipient.character == principal)
            .flat_map(|recipient| recipient.objective_actions.iter().map(String::as_str))
            .collect()
    }
}

/// Capture memory only; there is no independently drained queue here. Sessions are
/// bounded by the runtime's committed player census. Replayed corpse projections retain
/// their first capture, bounded by the carrier's existing pinned/unpinned corpse ceilings.
#[derive(Debug, Default)]
pub(super) struct GrizzlyCaptureCache {
    guardians: Vec<guardians::GuardianSlot>,
    sessions: Vec<TaskSnapshot>,
    equipment: std::collections::HashMap<GameSessionId, (ExactActorRef, EquipmentSnapshot)>,
    deaths: Vec<(ExactActorRef, [u8; 16], Arc<FrozenGrizzlyDeath>)>,
    encounters: Vec<encounters::EncounterRun>,
    pub(super) hits: super::quest_hits::queue::HitQueue,
}

impl GrizzlyCaptureCache {
    pub(super) fn install_equipment(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        equipment: EquipmentSnapshot,
    ) {
        self.equipment
            .retain(|session, (actor, _)| runtime.player_control_facts(*actor, *session).is_ok());
        self.equipment.insert(session, (actor, equipment));
    }

    pub(super) fn equipment_for(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<EquipmentSnapshot> {
        self.equipment
            .get(&session)
            .filter(|(owner, _)| *owner == actor)
            .map(|(_, equipment)| equipment.clone())
    }

    fn remember(
        &mut self,
        target: ExactActorRef,
        occurrence: [u8; 16],
        captured: impl FnOnce(&Self) -> FrozenGrizzlyDeath,
    ) -> Arc<FrozenGrizzlyDeath> {
        if let Some((_, _, death)) = self.deaths.iter().find(|(_, id, _)| *id == occurrence) {
            return Arc::clone(death);
        }
        let frozen = Arc::new(captured(self));
        self.deaths.push((target, occurrence, Arc::clone(&frozen)));
        frozen
    }
}

/// Select only the observed source roster. Cache absence is unavailable, never an
/// invented solo group. Mutation authority is qualified separately at settlement.
pub(super) fn participants(source: &PartySnapshot, principal: [u8; 16]) -> Option<Vec<[u8; 16]>> {
    if source.character != principal || !source.is_well_formed() {
        return None;
    }
    Some(if source.party_id.is_some() && source.shared_xp_enabled {
        source
            .members
            .iter()
            .map(|member| member.character)
            .collect()
    } else {
        vec![principal]
    })
}

#[allow(clippy::too_many_arguments)]
fn freeze_at(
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
                    let Some(at) = corpse.and_then(super::quest_callbacks::native) else {
                        continue;
                    };
                    death_source = NativeDeathSource::PositionedParty {
                        source: Arc::clone(&native_source),
                        position: (at.x, at.y, at.floor),
                        hunt_at: hunt_at.filter(|_| spike.is_some()),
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
                native.push(super::quest_kills::Recipient {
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
                });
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
        source_party: OnceLock::new(),
        native_goals: None,
    }
}

#[cfg(test)]
fn freeze(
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
pub(super) fn tracks_native_creature(queue: &KillSettlementQueue, creature: &str) -> bool {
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

pub(super) fn tracks_creature(creature: &str) -> bool {
    native_goals::tracks_creature(creature)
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
pub(super) fn capture(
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
                use crate::durability::quest_state::native_kills::{NativeDeathSource, QualifiedDeath};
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
            frozen.native.extend(super::quest_batch3_c::capture(
                runtime,
                entry,
                principal_present,
                room_source,
                live.iter().map(|snapshot| super::quest_batch3_c::Snapshot {
                    actor: snapshot.actor,
                    session: snapshot.session,
                    character: snapshot.character,
                    lease_generation: snapshot.lease_generation,
                    observed_revision: snapshot.observed_revision,
                    objectives: snapshot.source_objectives.clone(),
                }),
            ));
                frozen.native.extend(encounters::capture(
                    runtime,
                    entry,
                    &live,
                    &cache.encounters,
                    principal_present,
                ));
            frozen.native_goals = native_goals::freeze(runtime, entry, principal_present, &live);
            frozen
        }),
    );
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A single installation follows every successful or failed quest copy refresh. No
    /// database await holds these guards; a task must be visible before a later death can
    /// capture it. The durable owner also rejects a task run restarted after this revision.
    pub(super) async fn refresh_grizzly_kill_snapshot(&self, session: GameSessionId) {
        let (runtime, attack) = self.quest_turn_with(&self.states.attack).await;
        self.refresh_grizzly_kill_snapshot_in_runtime(&runtime, session, attack.kills());
    }

    /// Publish capture eligibility while the callback already holds the runtime owner.
    pub(super) fn refresh_grizzly_kill_snapshot_in_runtime(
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
            super::operator_event("quest_hit_snapshot_capacity_refused");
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

    fn grizzly_kill_snapshots_in_turn(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
    ) -> (
        Option<TaskSnapshot>,
        Option<super::quest_hits::queue::Snapshot>,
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
                        super::quest_hits::queue::Snapshot::new(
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
                            active_goals: native_goals::active(&tracks),
                            objective_keys: oteryn_gameplay_quests::quest::death_objectives::load()
                                .ok()
                                .into_iter()
                                .flatten()
                                .filter(|objective| objective.active(&tracks))
                                .map(|objective| objective.key.clone())
                                .collect(),
                            source_objectives: oteryn_gameplay_quests::quest::source_deaths::active(
                                &tracks,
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
    pub(super) fn refresh_grizzly_kill_snapshot_in_turn(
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

    async fn credit_grizzly_death(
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
            super::quest_kills::resolve_source_party(self, entry, frozen).await?;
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
                        super::operator_event(&format!("grizzly_kill_refused reason={error:?}"))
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
                        super::operator_event(&format!("quest_death_refused reason={error:?}"))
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
pub(super) async fn settle(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &PendingKillSettlement,
    ordinary: impl std::future::Future<Output = Result<SettleReport, DurabilityError>>,
) -> Result<SettleReport, DurabilityError> {
    super::quest_kills::settle(admission, entry).await?;
    if entry
        .grizzly
        .as_ref()
        .is_some_and(|frozen| frozen.sequence_terminal)
    {
        let Ok(states) = admission.states.spell_states.try_lock() else {
            return Ok(SettleReport {
                verdict: super::kill_reward::SettleVerdict::Retry,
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "grizzly_kills/tests.rs"]
mod tests;

/// Quest eligibility frozen by the existing admitted encounter owner, before its
/// entry publishes. Social-party membership does not choose encounter recipients.
#[derive(Debug, Clone)]
pub(super) struct EncounterCredit {
    pub(super) actor: ExactActorRef,
    session: GameSessionId,
    character: [u8; 16],
    lease_generation: u64,
    observed_revision: u64,
    counters: Vec<&'static str>,
    source: PartySnapshot,
}

pub(super) fn capture_encounter_admission(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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

pub(super) fn freeze_encounter_credit(
    runtime: &ChannelRuntimeV1,
    states: &super::actor_spell::ChannelSpellStates,
    creature: &str,
    admitted: &[EncounterCredit],
    shares: &[crate::foundation::RewardDamageShare],
    hard_death: Option<crate::foundation::CreatureDeathOccurrenceKey>,
) -> Vec<super::quest_kills::Recipient> {
    let mut recipients = Vec::new();
    for participant in admitted {
        if states.is_dead(participant.actor)
            || !shares.iter().any(|share| {
                share.total > 0
                    && share.character.as_bytes() == &participant.character
                    && share.session == Some(participant.session)
                    && share.lease_generation == Some(participant.lease_generation)
            })
            || !runtime
                .bound_attacker_lease(participant.actor, participant.session)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == &participant.character
                        && lease.generation() == participant.lease_generation
                })
        {
            continue;
        }
        if let Some(death) = hard_death {
            use crate::durability::quest_state::{
                native_kills::{NativeDeathSource, NativeQuestDeath},
                source_deaths::SourceDeathContext,
            };
            let Ok(position) = runtime.read_actor_position(participant.actor) else {
                continue;
            };
            let at = position.position();
            use oteryn_gameplay_quests::quest::source_deaths;
            for transition in source_deaths::arbaziloth_hard_transitions().filter(|key| {
                !source_deaths::is_arbaziloth_hard_counter(key)
                    || *key == source_deaths::HARD_INCREMENT
            }) {
                recipients.push(super::quest_kills::Recipient {
                    actor: participant.actor,
                    session: participant.session,
                    character: participant.character,
                    lease_generation: participant.lease_generation,
                    death: NativeQuestDeath {
                        transition: transition.into(),
                        definition_hash: None,
                        creature: creature.into(),
                        observed_revision: participant.observed_revision,
                        source: NativeDeathSource::ArbazilothHard {
                            death,
                            source: SourceDeathContext {
                                scope: death.runtime_scope(),
                                scope_generation: death.scope_ownership_generation().get(),
                                character: participant.character,
                                session: participant.session,
                                lease_generation: participant.lease_generation,
                                position: [at.x, at.y, -i32::from(at.floor)],
                                dealt_damage: true,
                                protected_victory: None,
                                top_damage_character: None,
                            },
                        },
                    },
                });
            }
            continue;
        }
        // This is the participant's actual World-owned party snapshot. It neither
        // fabricates an encounter as a social party nor fans credit out to its members.
        let source = runtime
            .cached_world_party(participant.actor, participant.session)
            .ok()
            .flatten()
            .filter(|s| s.character == participant.character && s.is_well_formed())
            .unwrap_or(&participant.source);
        let source = Arc::new(source.clone());
        for counter in participant
            .counters
            .iter()
            .filter_map(|key| oteryn_gameplay_quests::quest::native_kills::counter(key))
            .filter(|c| c.creature == creature)
        {
            recipients.push(super::quest_kills::Recipient {
                actor: participant.actor,
                session: participant.session,
                character: participant.character,
                lease_generation: participant.lease_generation,
                death: crate::durability::quest_state::native_kills::NativeQuestDeath {
                    transition: counter.transition.into(),
                    definition_hash: None,
                    creature: creature.into(),
                    observed_revision: participant.observed_revision,
                    source: crate::durability::quest_state::native_kills::NativeDeathSource::Party(
                        Arc::clone(&source),
                    ),
                },
            });
        }
    }
    recipients
}

pub(super) fn retain_library_room_credit(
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

/// Capture present members of the admitted roster at the exact terminal death.
pub(super) fn freeze_reward_room_credit(
    runtime: &ChannelRuntimeV1,
    states: &super::actor_spell::ChannelSpellStates,
    entry: &PendingKillSettlement,
    admitted: &[EncounterCredit],
) -> Vec<super::quest_kills::Recipient> {
    use crate::durability::quest_state::{
        native_kills::{NativeDeathSource, NativeQuestDeath},
        source_deaths::SourceDeathContext,
    };
    let death = entry.facts.death;
    let Ok(rules) = oteryn_gameplay_quests::quest::source_deaths::rules() else {
        return Vec::new();
    };
    let Some(rule) = rules.iter().find(|rule| {
        rule.reward_destination.is_some()
            && rule.matches_creature(&entry.creature)
            && rule.recipient(
                [
                    entry.facts.corpse.x,
                    entry.facts.corpse.y,
                    -i32::from(entry.facts.corpse.floor),
                ],
                false,
            )
    }) else {
        return Vec::new();
    };
    admitted
        .iter()
        .filter_map(|member| {
            let at = runtime.read_actor_position(member.actor).ok()?.position();
            let position = [at.x, at.y, -i32::from(at.floor)];
            let lease = runtime
                .bound_attacker_lease(member.actor, member.session)
                .ok()?;
            if !rule.recipient(position, false)
                || states.is_dead(member.actor)
                || lease.character_id().as_bytes() != &member.character
                || lease.generation() != member.lease_generation
            {
                return None;
            }
            Some(super::quest_kills::Recipient {
                actor: member.actor,
                session: member.session,
                character: member.character,
                lease_generation: member.lease_generation,
                death: NativeQuestDeath {
                    transition: rule.transition.clone(),
                    definition_hash: None,
                    creature: entry.creature.clone(),
                    observed_revision: member.observed_revision,
                    source: NativeDeathSource::Source(SourceDeathContext {
                        scope: death.runtime_scope(),
                        scope_generation: death.scope_ownership_generation().get(),
                        character: member.character,
                        session: member.session,
                        lease_generation: member.lease_generation,
                        position,
                        dealt_damage: false,
                        protected_victory: None,
                        top_damage_character: None,
                    }),
                },
            })
        })
        .collect()
}

/// The source credits the most-damage player's observed party within this attempt.
pub(super) fn freeze_opposed_forces_credit(
    runtime: &ChannelRuntimeV1,
    states: &super::actor_spell::ChannelSpellStates,
    room: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    admitted: &[EncounterCredit],
    entry: &PendingKillSettlement,
) -> Vec<super::quest_kills::Recipient> {
    use crate::durability::quest_state::native_kills::{NativeDeathSource, NativeQuestDeath};
    let principal = entry.facts.principal;
    let Some(source) = entry
        .grizzly
        .as_ref()
        .and_then(|frozen| frozen.source.as_ref())
    else {
        return Vec::new();
    };
    let Some(members) = participants(source, *principal.character.as_bytes()) else {
        return Vec::new();
    };
    if !admitted.iter().any(|a| {
        a.actor == principal.actor
            && a.session == principal.session
            && a.lease_generation == principal.lease_generation
    }) || !runtime
        .read_actor_position(principal.actor)
        .is_ok_and(|at| super::quest_callbacks::room_contains(room, at.position()))
    {
        return Vec::new();
    }
    let source = Arc::new(source.clone());
    admitted
        .iter()
        .filter(|participant| {
            members.contains(&participant.character)
                && !states.is_dead(participant.actor)
                && runtime
                    .bound_attacker_lease(participant.actor, participant.session)
                    .is_ok_and(|lease| {
                        lease.generation() == participant.lease_generation
                            && lease.character_id().as_bytes() == &participant.character
                    })
                && runtime
                    .read_actor_position(participant.actor)
                    .is_ok_and(|at| super::quest_callbacks::room_contains(room, at.position()))
        })
        .flat_map(|participant| {
            let source = &source;
            participant.counters.iter().filter_map(move |key| {
                let counter = oteryn_gameplay_quests::quest::native_kills::counter(key)?;
                (counter.creature == entry.creature).then(|| super::quest_kills::Recipient {
                    actor: participant.actor,
                    session: participant.session,
                    character: participant.character,
                    lease_generation: participant.lease_generation,
                    death: NativeQuestDeath {
                        transition: (*key).into(),
                        definition_hash: None,
                        creature: entry.creature.clone(),
                        observed_revision: participant.observed_revision,
                        source: NativeDeathSource::Party(Arc::clone(source)),
                    },
                })
            })
        })
        .collect()
}

pub(super) fn capture_sequence_native_credit(
    entry: &mut PendingKillSettlement,
    recipients: Vec<super::quest_kills::Recipient>,
) {
    let frozen = Arc::make_mut(
        entry
            .grizzly
            .get_or_insert_with(|| Arc::new(FrozenGrizzlyDeath::default())),
    );
    frozen.sequence_terminal = true;
    frozen.native.extend(recipients);
}

pub(super) fn replace_encounter_native_credit(
    entry: &mut PendingKillSettlement,
    recipients: Vec<super::quest_kills::Recipient>,
) {
    let frozen = entry
        .grizzly
        .get_or_insert_with(|| Arc::new(FrozenGrizzlyDeath::default()));
    Arc::make_mut(frozen).native = recipients;
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod encounter_credit_tests {
    use super::*;
    use crate::foundation::*;
    use oteryn_gameplay_entities::carrier::{ActorState, LocalPosition};

    fn id(tag: u8) -> [u8; 16] {
        [1, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
    }

    #[test]
    fn admitted_damage_dealers_get_credit_without_last_hit_and_outside_principal_does_not()
    -> Result<(), CarrierError> {
        let world = WorldId::decode(&id(1)).map_err(|_| CarrierError::PlanConflict)?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(|_| CarrierError::PlanConflict)?,
            NodeId::decode(&id(3)).map_err(|_| CarrierError::PlanConflict)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            ChannelContentPin::test(world),
        )?;
        let mut credits = Vec::new();
        for tag in 4..=6 {
            let session =
                GameSessionId::decode(&id(tag)).map_err(|_| CarrierError::PlanConflict)?;
            let character =
                CharacterId::decode(&id(tag + 10)).map_err(|_| CarrierError::PlanConflict)?;
            let lease = crate::foundation::CharacterLease::new(character, 1)
                .map_err(|_| CarrierError::PlanConflict)?;
            let (carrier, continuity) = runtime.encounter_parts_mut();
            let actor = carrier.admit_bound_test_attacker(continuity, session, lease)?;
            runtime.initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
            )?;
            let source = PartySnapshot {
                world: *world.as_bytes(),
                character: *character.as_bytes(),
                party_id: None,
                revision: None,
                leader: None,
                shared_xp_enabled: false,
                members: Vec::new(),
                observed_database_micros: 1,
            };
            runtime.project_world_party(actor, session, source.clone())?;
            credits.push(EncounterCredit {
                actor,
                session,
                character: *character.as_bytes(),
                lease_generation: 1,
                observed_revision: 1,
                source,
                counters: vec!["oteryn:quest-transition/native-kills/cults-essence"],
            });
        }
        let shares: Vec<_> = credits
            .iter()
            .enumerate()
            .map(|(i, p)| {
                Ok(crate::foundation::RewardDamageShare {
                    character: CharacterId::decode(&p.character)
                        .map_err(|_| CarrierError::PlanConflict)?,
                    total: (i as u64 + 1) * 10,
                    summon: 0,
                    lease_generation: Some(p.lease_generation),
                    session: Some(p.session),
                    last_damage_at_ms: Some(1),
                })
            })
            .collect::<Result<Vec<_>, CarrierError>>()?;
        let target = ExactActorRef(runtime.admit_encounter_fixture_actor(
            ActorState(0),
            "oteryn:creature.essence_of_malice",
            100,
            Some(LocalPosition {
                x: 101,
                y: 100,
                floor: 7,
            }),
        )?);
        let outsider = &credits[2];
        runtime
            .borrow_exact_actor_commit()
            .commit_damage_for_bound_attacker(
                target,
                outsider.actor,
                CommandRef::new(
                    outsider.session,
                    CommandId::new(1).map_err(|_| CarrierError::PlanConflict)?,
                ),
                0,
                OwnerDamageCommand {
                    target: b"oteryn:creature.essence_of_malice",
                    occurrence: b"phase",
                    binding: b"phase",
                    damage: 100,
                },
            )?;
        let mut death = runtime.borrow_combat_death();
        let lethal = death.committed_lethal_receipt(target)?;
        death.project_committed_lethal(lethal)?;
        let states = super::super::actor_spell::ChannelSpellStates::default();
        let result = freeze_encounter_credit(
            &runtime,
            &states,
            "oteryn:creature.essence_of_malice",
            &credits[..2],
            &shares,
            None,
        );
        assert_eq!(result.len(), 2);
        assert!(
            result
                .iter()
                .all(|recipient| recipient.character != outsider.character)
        );
        use oteryn_gameplay_quests::quest::source_deaths::{
            ARBAZILOTH_ENRAGED, is_arbaziloth_hard_counter,
        };
        let enraged = ExactActorRef(runtime.admit_encounter_fixture_actor(
            ActorState(0),
            ARBAZILOTH_ENRAGED,
            100,
            Some(LocalPosition {
                x: 102,
                y: 100,
                floor: 7,
            }),
        )?);
        for (participant, damage) in credits.iter().zip([20, 30, 50]) {
            runtime
                .borrow_exact_actor_commit()
                .commit_damage_for_bound_attacker(
                    enraged,
                    participant.actor,
                    CommandRef::new(
                        participant.session,
                        CommandId::new(2).map_err(|_| CarrierError::PlanConflict)?,
                    ),
                    0,
                    OwnerDamageCommand {
                        target: ARBAZILOTH_ENRAGED.as_bytes(),
                        occurrence: b"hard-win",
                        binding: b"hard-win",
                        damage,
                    },
                )?;
        }
        let mut death = runtime.borrow_combat_death();
        let lethal = death.committed_lethal_receipt(enraged)?;
        death.project_committed_lethal(lethal)?;
        let (occurrence, _) = death.projected_death(enraged)?;
        let hard_shares = death.reward_damage_shares(enraged)?;
        let hard = freeze_encounter_credit(
            &runtime,
            &states,
            ARBAZILOTH_ENRAGED,
            &credits[..2],
            &hard_shares,
            Some(occurrence),
        );
        for admitted in &credits[..2] {
            assert_eq!(
                hard.iter()
                    .filter(|recipient| {
                        recipient.character == admitted.character
                            && is_arbaziloth_hard_counter(&recipient.death.transition)
                    })
                    .count(),
                1,
            );
        }
        assert!(
            hard.iter()
                .all(|recipient| recipient.character != credits[2].character)
        );

        runtime.remove_test_actor(credits[0].actor)?;
        let result = freeze_encounter_credit(
            &runtime,
            &states,
            "oteryn:creature.essence_of_malice",
            &credits[..2],
            &shares,
            None,
        );
        assert_eq!(
            result.len(),
            1,
            "a retired admitted actor cannot credit its replacement"
        );
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CreditContent {
    principal_first: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static CREDIT: std::sync::LazyLock<CreditContent> = std::sync::LazyLock::new(|| {
    let content: CreditContent = serde_json::from_str(include_str!(
        "../../../../../content/quests/kill-credit.json"
    ))
    .expect("invalid quests/kill-credit content");

    content
});

#[test]
fn load_credit_content() {
    assert!(!CREDIT.principal_first.is_empty());
}
