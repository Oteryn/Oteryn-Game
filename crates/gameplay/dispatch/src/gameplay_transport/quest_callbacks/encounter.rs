//! Source parties are the players standing on the exact staging tiles, not a social-party id.
use super::super::grizzly_kills::KosheiVisitClaim;
use super::*;
use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use crate::map::{facts::QuestCallbackProjection, view::EntryFacts};
use oteryn_gameplay_encounters::bosses::boreth::native_death::BorethCarrierExt;
use oteryn_gameplay_entities::carrier::encounter_access::{
    EncounterDefenders, StagedQuestEncounter,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY;
use oteryn_gameplay_quests::quest::world_callbacks::ActorRelativeSpawn;
use oteryn_gameplay_quests::quest::world_callbacks::{ClearedEncounterWave, EncounterDeployment};
use std::sync::Arc;

struct PreparedPhase {
    phase: Option<super::super::encounter_phases::ActivePhase>,
    actors: Vec<ExactActorRef>,
    roster: Option<EncounterDefenders>,
}

struct EncounterCreditPublication {
    cache: std::sync::Arc<std::sync::Mutex<super::super::grizzly_kills::GrizzlyCaptureCache>>,
    prepared: super::super::grizzly_kills::PreparedEncounter,
}

pub(super) struct StagedSourceBoss<'owner> {
    native: StagedQuestEncounter<'owner, PreparedPhase>,
    players: Vec<(ExactActorRef, GameSessionId, MovementPositionSnapshot)>,
    capture: Option<EncounterCreditPublication>,
    visit: Option<EncounterVisit>,
}

impl StagedSourceBoss<'_> {
    pub(super) fn reserve_native(
        self,
    ) -> Result<
        oteryn_gameplay_entities::carrier::encounter_access::ReservedQuestEncounter,
        oteryn_gameplay_entities::CarrierError,
    > {
        self.native.reserve()
    }

    pub(super) fn participant_positions(
        &self,
    ) -> &[(ExactActorRef, GameSessionId, MovementPositionSnapshot)] {
        &self.players
    }

    pub(super) fn participant_sessions(&self) -> impl Iterator<Item = GameSessionId> + '_ {
        self.visit
            .iter()
            .flat_map(|visit| visit.participants.iter().map(|(_, session)| *session))
    }
}

pub(in crate::gameplay_transport) fn room_contains(
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    at: MovementLocalPosition,
) -> bool {
    at.floor == -i16::from(encounter.room_min.floor)
        && (i32::from(encounter.room_min.x)..=i32::from(encounter.room_max.x)).contains(&at.x)
        && (i32::from(encounter.room_min.y)..=i32::from(encounter.room_max.y)).contains(&at.y)
}

tokio::task_local! {
    pub(super) static STEP_ORIGIN: Option<MovementLocalPosition>;
}

struct RoomReturn {
    due: u64,
    exit: MovementLocalPosition,
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
}

pub(super) fn koshei_defender(
    runtime: &ChannelRuntimeV1,
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    census: &[(
        ExactActorRef,
        MovementPositionSnapshot,
        Option<GameSessionId>,
    )],
) -> Result<ExactActorRef, UseDisposition> {
    let [monster] = encounter.monsters.as_slice() else {
        return Err(UseDisposition::Rejected);
    };
    let mut defenders = census.iter().filter_map(|(actor, pos, session)| {
        (session.is_none()
            && room_contains(encounter, pos.position())
            && runtime.matches_live_creature_identity(*actor, monster.creature.as_bytes())
            && runtime.creature_spawn_cell(*actor) == Some(local(monster.position)))
        .then_some(*actor)
    });
    let defender = defenders.next().ok_or(UseDisposition::Occupied)?;
    if defenders.next().is_some() {
        return Err(UseDisposition::Occupied);
    }
    Ok(defender)
}

pub(super) struct EncounterVisit {
    room_return: Option<RoomReturn>,
    room: oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    participants: Vec<(ExactActorRef, GameSessionId)>,
    creatures: Vec<ExactActorRef>,
    native_claim: Option<Arc<KosheiVisitClaim>>,
    recovery: Option<VisitRecovery>,
    lease: Option<RoomLease>,
    follow_up: Option<ClearedEncounterWave>,
    defeated: Vec<ExactActorRef>,
    deadline: Option<u64>,
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
}

struct VisitRecovery {
    source: String,
    quest: String,
    due_us: u64,
    defeated: bool,
    return_to: MovementLocalPosition,
}

impl EncounterVisit {
    pub(super) fn next_due_us(&self) -> Option<u64> {
        self.deadline
            .into_iter()
            .chain(self.lease.as_ref().map(|lease| lease.deadline))
            .chain(self.room_return.as_ref().map(|timer| timer.due))
            .min()
    }

    pub(super) fn recovery_due_us(&self) -> Option<u64> {
        self.recovery
            .as_ref()
            .filter(|recovery| !recovery.defeated)
            .map(|recovery| recovery.due_us)
    }
}

struct RoomLease {
    source: u64,
    deadline: u64,
    scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    content: [u8; 32],
    completion: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl EncounterVisit {
    fn active(&self, runtime: &ChannelRuntimeV1, now: u64) -> bool {
        if let Some(lease) = &self.lease {
            return !lease
                .completion
                .as_ref()
                .is_some_and(|done| done.load(std::sync::atomic::Ordering::Relaxed))
                && now < lease.deadline
                && lease.scope == runtime.encounter_owner_scope()
                && lease.content == runtime.content_pin().server_artifact_digest();
        }
        self.native_claim
            .as_ref()
            .is_none_or(|claim| claim.holds(runtime))
            && (self.room_return.is_some()
                || self.deadline.is_some()
                || self
                    .creatures
                    .iter()
                    .any(|actor| runtime.contains_live_creature(*actor)))
    }
}

impl PendingCallbacks {
    /// Called after the fenced temple placement and the matching vitals refill.
    /// A defender already killed keeps its existing settlement.
    pub(in crate::gameplay_transport) fn retire_respawned_koshei_visit(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.retire_koshei_visit(runtime, actor, session, None);
    }

    pub(in crate::gameplay_transport) fn retire_koshei_visit(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        moved_to: Option<MovementLocalPosition>,
    ) {
        let visits = self
            .encounters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for visit in visits.iter() {
            if let Some(claim) = &visit.native_claim
                && visit.participants.contains(&(actor, session))
                && moved_to.is_none_or(|at| !room_contains(&visit.room, at))
                && visit.active(runtime, 0)
            {
                claim.retire(runtime, actor, session);
            }
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn spawn_relative_quest_creature(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        spawn: &ActorRelativeSpawn,
    ) {
        let Some(at) = runtime
            .read_actor_position(actor)
            .ok()
            .and_then(|p| native(p.position()))
        else {
            return;
        };
        let Some(position) = spawn.resolve(Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        }) else {
            return;
        };
        let at = local(position);
        if !self.quest_spawn_cell_available(runtime, map, position) {
            return;
        }
        if let Ok(policy) = runtime.companion_policy(&spawn.creature) {
            // An occupied or unavailable destination consumes the single attempt.
            let _ = runtime.commit_quest_creature_spawn(&[(
                &spawn.creature,
                policy.maximum_health,
                at,
            )]);
        }
    }

    pub(super) fn quest_spawn_cell_available(
        &self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        position: Position,
    ) -> bool {
        let at = local(position);
        self.movement_cells.index().lookup(
            self.movement_cells.scope(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        ) == Ok(CollisionClass::Walkable)
            && !map
                .facts
                .quest_callback_blocked(map.overlay.base(), tile(position), false)
            && runtime.positioned_melee_census().is_ok_and(|census| {
                census
                    .iter()
                    .all(|(_, position, _)| position.position() != at)
            })
    }

    pub(super) fn has_encounter_victory(
        &self,
        runtime: &ChannelRuntimeV1,
        callback: &Callback,
        source: &str,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        self.states
            .quest_callbacks
            .encounters
            .lock()
            .is_ok_and(|visits| {
                visits.iter().any(|visit| {
                    visit.recovery.as_ref().is_some_and(|recovery| {
                        recovery.source == source
                            && recovery.quest == callback.quest
                            && (recovery.defeated
                                || visit
                                    .creatures
                                    .iter()
                                    .any(|&creature| runtime.retains_corpse_projection(creature)))
                    }) && visit.participants.as_slice() == [(actor, session)]
                        && room_contains(&visit.room, position)
                })
            })
    }

    pub(super) fn drain_encounter_recovery(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
    ) {
        let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
            return;
        };
        let now = self.owner_now().get();
        let closed = crate::map::floor::BundleDoors(&map.facts);
        visits.retain_mut(|visit| {
            let (Some(recovery), &[(actor, session)]) =
                (&mut visit.recovery, visit.participants.as_slice())
            else {
                return true;
            };
            let current = runtime.read_actor_position(actor).ok().filter(|position| {
                room_contains(&visit.room, position.position())
                    && runtime.player_control_facts(actor, session).is_ok()
                    && !states.is_dead(actor)
            });
            if let Some(before) = current {
                // Keep the exact victorious visit for the treasure STEP.
                recovery.defeated |= visit
                    .creatures
                    .iter()
                    .any(|&creature| runtime.retains_corpse_projection(creature));
                if recovery.defeated
                    || now < recovery.due_us
                    || !visit
                        .creatures
                        .iter()
                        .any(|&creature| runtime.contains_live_creature(creature))
                {
                    return true;
                }
                if !states.spell_idle(runtime, actor, session) {
                    return true;
                }
                let Some(state) = states.get_mut(runtime, actor, session) else {
                    return true;
                };
                let Some(next) = state.after_base_health_recovery() else {
                    return true;
                };
                let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
                    runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    before,
                    recovery.return_to,
                    &closed,
                ) else {
                    return true;
                };
                let Ok(after) = runtime.commit_source_step(proof) else {
                    return true;
                };
                // Both owners stay locked from proof through publication.
                *state = next;
                self.project_encounter_movements(
                    runtime,
                    states,
                    map,
                    vec![(actor, session, before)],
                    vec![after],
                );
                self.states.chat.push_quest_feedback(
                    session,
                    "Time expired. You were returned from the encounter.",
                );
            }
            for &creature in &visit.creatures {
                if runtime.contains_live_creature(creature)
                    && runtime.remove_encounter_actor(creature).is_err()
                {
                    return true;
                }
            }
            false
        });
    }

    pub(in crate::gameplay_transport) async fn settle_quest_encounter_death(
        &self,
        target: ExactActorRef,
        creature: &str,
        position: MovementLocalPosition,
    ) -> bool {
        let boreth = creature == "oteryn:creature.boreth";
        if !boreth
            && !self
                .states
                .quest_callbacks
                .encounters
                .lock()
                .is_ok_and(|visits| {
                    visits
                        .iter()
                        .any(|visit| visit.follow_up.is_some() && visit.creatures.contains(&target))
                })
        {
            return true;
        }
        let mut runtime = self.runtime.lock().await;
        if boreth {
            let Ok(mut ledger) = self.states.quest_callbacks.boreth_deaths.lock() else {
                return false;
            };
            return runtime.commit_boreth_death(&mut ledger, target).is_ok();
        }
        let mut states = self.states.spell_states.lock().await;
        let (Ok(mut visits), Some(map)) = (
            self.states.quest_callbacks.encounters.lock(),
            self.bundle_map(),
        ) else {
            return true;
        };
        let Some(visit) = visits.iter_mut().find(|visit| {
            visit.follow_up.is_some()
                && visit.creatures.contains(&target)
                && room_contains(&visit.room, position)
        }) else {
            return true;
        };
        if !visit.defeated.contains(&target) {
            visit.defeated.push(target);
        }
        if visit.defeated.len() != visit.creatures.len() {
            return true;
        }
        let Some(wave) = visit.follow_up.as_ref() else {
            return true;
        };
        let Ok(census) = runtime.positioned_melee_census() else {
            return false;
        };
        let doors = crate::map::floor::BundleDoors(&map.facts);
        let mut players = Vec::new();
        let mut proofs = Vec::new();
        for &(actor, from, session) in &census {
            let Some(session) = session else { continue };
            if !room_contains(&visit.room, from.position()) || states.is_dead(actor) {
                continue;
            }
            let blocked =
                super::super::pvp_live::pz_blocked(&states, actor, session, self.owner_now());
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_member(
                &runtime,
                self.movement_cells(),
                actor,
                session,
                from,
                local(wave.destination),
                blocked,
                &doors,
                true,
            ) else {
                return false;
            };
            players.push((actor, session, from));
            proofs.push(proof);
        }
        if players.is_empty() {
            visit.follow_up = None;
            return true;
        }
        let mut monsters = Vec::with_capacity(wave.monsters.len());
        for monster in &wave.monsters {
            let at = local(monster.position);
            if self.movement_cells.index().lookup(
                self.movement_cells.scope(),
                LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            ) != Ok(CollisionClass::Walkable)
                || map.facts.quest_callback_blocked(
                    map.overlay.base(),
                    tile(monster.position),
                    false,
                )
                || census
                    .iter()
                    .any(|(_, snapshot, _)| snapshot.position() == at)
            {
                return false;
            }
            let Ok(policy) = runtime.companion_policy(&monster.creature) else {
                return false;
            };
            monsters.push((monster.creature.as_str(), policy.maximum_health, at));
        }
        let Ok((snapshots, actors)) = runtime.commit_quest_encounter_with_phase(
            proofs,
            &monsters,
            |_, actors| Ok(actors.to_vec()),
            || true,
        ) else {
            return false;
        };
        visit.room.room_min.floor = wave.destination.floor;
        visit.room.room_max.floor = wave.destination.floor;
        visit.participants = players
            .iter()
            .map(|(actor, session, _)| (*actor, *session))
            .collect();
        visit.creatures = actors;
        visit.follow_up = None;
        visit.defeated.clear();
        drop(visits);
        self.project_encounter_movements(&mut runtime, &mut states, map, players, snapshots);
        true
    }

    pub(in crate::gameplay_transport) fn encounter_blocks_channel_switch(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        if self.states.grizzly_boss.has_pending(session)
            || self
                .states
                .quest_callbacks
                .ground_arrivals
                .lock()
                .map_or(true, |arrivals| arrivals.contains_key(&session))
        {
            return true;
        }
        let callbacks = &self.states.quest_callbacks;
        if callbacks.encounters.lock().map_or(true, |visits| {
            visits.iter().any(|visit| {
                visit.participants.contains(&(actor, session))
                    && room_contains(&visit.room, position)
                    && visit.active(runtime, self.owner_now().get())
            })
        }) {
            return true;
        }
        if callbacks.shared_trials.lock().map_or(true, |trials| {
            trials.blocks_switch((actor, session), position)
        }) {
            return true;
        }
        self.bundle_map().is_some_and(|map| {
            let now = self.owner_now().get();
            callbacks.timed.lock().map_or(true, |visits| {
                visits.iter().any(|visit| {
                    visit.contains_participant(runtime, map, actor, session, position, now)
                })
            })
        })
    }

    pub(super) fn drain_encounter_visits(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        now: u64,
    ) {
        let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
            return;
        };
        visits.retain_mut(|visit| {
            if let Some(lease) = &visit.lease {
                if visit.active(runtime, now) {
                    return true;
                }
                if lease.scope != runtime.encounter_owner_scope()
                    || lease.content != runtime.content_pin().server_artifact_digest()
                    || lease
                        .completion
                        .as_ref()
                        .is_some_and(|done| done.load(std::sync::atomic::Ordering::Relaxed))
                {
                    return false;
                }
                if visit.deadline.is_some_and(|retry| now < retry) {
                    return true;
                }
                let retired = states
                    .encounter_phases
                    .retire_group_forms(runtime, lease.source);
                visit.creatures.retain(|&actor| {
                    runtime.contains_live_creature(actor)
                        && runtime.remove_encounter_actor(actor).is_err()
                });
                let retry = !retired || !visit.creatures.is_empty();
                visit.deadline = retry.then(|| now.saturating_add(100_000));
                return retry;
            }
            let Some((timeout, deadline)) = visit.room.visit_timeout.zip(visit.deadline) else {
                return true;
            };
            if visit.scope != runtime.encounter_owner_scope() {
                return false;
            }
            let Some(&(actor, session)) = visit.participants.first() else {
                return false;
            };
            let occupant = runtime.read_actor_position(actor).ok().filter(|expected| {
                runtime
                    .present_player_lease(actor)
                    .is_ok_and(|(held, _)| held == session)
                    && room_contains(&visit.room, expected.position())
            });
            if let Some(expected) = occupant {
                if now < deadline {
                    return true;
                }
                let doors = crate::map::floor::BundleDoors(&map.facts);
                let moved = crate::map::floor::prepare_quest_encounter_ejection(
                    runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    expected,
                    local(timeout.exit),
                    &doors,
                )
                .ok()
                .and_then(|proof| runtime.commit_quest_relocation(vec![proof], || true).ok());
                let Some(snapshot) = moved else {
                    visit.deadline = Some(now.saturating_add(100_000));
                    return true;
                };
                self.project_encounter_movements(
                    runtime,
                    states,
                    map,
                    vec![(actor, session, expected)],
                    snapshot,
                );
            }
            visit.creatures.retain(|actor| {
                runtime.contains_live_creature(*actor)
                    && runtime.remove_encounter_actor(*actor).is_err()
            });
            if visit.creatures.is_empty() {
                false
            } else {
                visit.deadline = Some(now.saturating_add(100_000));
                true
            }
        });
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one owner turn binds party, native carrier, map and exact lever revision"
    )]
    pub(super) fn execute_quest_encounter(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
        preflight: bool,
        cause: QuestCause,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
        projection: Option<&QuestCallbackProjection>,
    ) -> UseDisposition {
        let now = self.owner_now().get();
        if let Some(encounter) = callback
            .effects
            .encounter
            .as_ref()
            .filter(|row| row.group_lease.is_some())
            && states
                .encounter_phases
                .boss_form_room_leased(encounter, key, now)
        {
            return UseDisposition::Occupied;
        }
        let group_encounter = callback
            .effects
            .encounter
            .as_ref()
            .filter(|row| row.group_lease.is_some());
        let now = self.owner_now().get();
        if group_encounter.is_some() {
            self.drain_encounter_visits(runtime, states, map, now);
        }
        let admit = |runtime: &mut ChannelRuntimeV1| {
            self.quest_encounter(
                runtime,
                states,
                actor,
                session,
                map,
                callback,
                key,
                expected_revision,
                after,
                preflight,
                cause,
                reservation,
                projection,
                None,
            )
        };
        let Some(encounter) = group_encounter else {
            return admit(runtime);
        };
        let Ok(visits) = self.states.quest_callbacks.encounters.lock() else {
            return UseDisposition::Rejected;
        };
        if visits.iter().any(|visit| {
            (visit.lease.is_some() || visit.active(runtime, now))
                && (visit
                    .lease
                    .as_ref()
                    .is_some_and(|lease| lease.source == key)
                    || encounter.overlaps_room(&visit.room))
        }) {
            return UseDisposition::Occupied;
        }
        drop(visits);
        let Some(native_gameplay) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return UseDisposition::Rejected;
        };
        if native_gameplay.install_companion_policies(runtime).is_err() {
            return UseDisposition::Rejected;
        }
        let Ok(census) = runtime.current_live_creature_census() else {
            return UseDisposition::Rejected;
        };
        let stale = census
            .into_iter()
            .filter(|&creature| {
                runtime
                    .read_actor_position(creature)
                    .is_ok_and(|at| room_contains(encounter, at.position()))
            })
            .collect::<Vec<_>>();
        match runtime.with_cleared_encounter_room(&stale, |runtime| {
            let disposition = admit(runtime);
            if disposition == UseDisposition::Committed && !preflight {
                Ok(disposition)
            } else {
                Err(disposition)
            }
        }) {
            Ok(Ok(disposition) | Err(disposition)) => disposition,
            Err(_) => UseDisposition::Rejected,
        }
    }

    pub(super) fn stage_source_boss<'owner>(
        &self,
        runtime: &'owner mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        source: &super::court_warlock::SourceBossUse<'_>,
    ) -> Result<StagedSourceBoss<'owner>, UseDisposition> {
        let mut staged = None;
        let disposition = self.quest_encounter(
            runtime,
            states,
            actor,
            session,
            source.map,
            source.callback,
            source.key,
            source.revision,
            source.after,
            false,
            source.cause,
            None,
            None,
            Some(&mut staged),
        );
        staged.ok_or(disposition)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "deployment uses the same native and participant staging as source levers"
    )]
    pub(super) fn stage_encounter_deployment<'owner>(
        &self,
        runtime: &'owner mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        after: EntryFacts,
        cause: QuestCause,
        reservation: &mut personal_encounter::Reservation<'_>,
    ) -> Result<StagedSourceBoss<'owner>, UseDisposition> {
        let mut staged = None;
        let disposition = self.quest_encounter(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            revision,
            after,
            false,
            cause,
            Some(reservation),
            None,
            Some(&mut staged),
        );
        staged.ok_or(disposition)
    }

    pub(super) fn publish_source_boss(
        &self,
        staged: StagedSourceBoss<'_>,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        lever: crate::map::facts::SourceBossLeverProjection,
    ) {
        self.publish_staged_encounter(staged, states, map, lever, None);
    }

    pub(super) fn publish_staged_encounter(
        &self,
        staged: StagedSourceBoss<'_>,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        lever: crate::map::facts::SourceBossLeverProjection,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
    ) {
        let (runtime, (snapshots, prepared)) = staged.native.publish();
        if let (Some(capture), Some(roster)) = (staged.capture, prepared.roster) {
            capture
                .cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .publish_encounter(capture.prepared, roster);
        }
        if let Some(phase) = prepared.phase {
            states
                .encounter_phases
                .active
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(phase);
        }
        if let Some(mut visit) = staged.visit {
            visit.creatures.clone_from(&prepared.actors);
            self.states
                .quest_callbacks
                .encounters
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(visit);
        }
        if let Some(reservation) = reservation {
            reservation.publish_staged(runtime, prepared.actors);
        }
        lever.publish();
        self.project_encounter_movements(runtime, states, map, staged.players, snapshots);
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the spawn retains the exact world and Character proofs"
    )]
    pub(super) async fn deliver_coffin(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected: u64,
        after: EntryFacts,
        cause: QuestCause,
        permit: &SpellLanePermit,
        fence: Option<CurrentCharacterGameplayFence>,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
        kind: VampireCoffinKind,
    ) -> UseDisposition {
        let (Some(fence), QuestCause::Use(command), Some(reservation)) =
            (fence, cause, reservation)
        else {
            return UseDisposition::Rejected;
        };
        let content = runtime.content_pin().server_artifact_digest();
        let Some(coffin) = map.facts.reserve_source_boss_lever(key, expected, after) else {
            return UseDisposition::Rejected;
        };
        let mut staged = None;
        let disposition = self.quest_encounter(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            expected,
            after,
            false,
            cause,
            Some(reservation),
            None,
            Some(&mut staged),
        );
        let Some(mut staged) = staged else {
            return disposition;
        };
        let [count] = staged.native.prepared().actors.as_slice() else {
            return UseDisposition::Rejected;
        };
        let count = *count;
        // Once this ID is sent to PostgreSQL, an uncertain commit must never
        // let a different creature inherit it from the original carrier.
        if staged.native.retain_spawn_generation(count).is_err() {
            return UseDisposition::Rejected;
        }
        let native = &mut staged.native;
        let delivery = self
            .root
            .deliver_vampire_coffin(
                self.character,
                self.holder,
                permit,
                fence.item_fence(),
                command,
                content,
                kind,
                count,
                move |previous| std::future::ready(native.retains_creature(previous)),
            )
            .await;
        #[cfg(test)]
        let delivery = if matches!(delivery, Ok(true))
            && self
                .states
                .quest_callbacks
                .lose_coffin_delivery_ack
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
        } else {
            delivery
        };
        if matches!(delivery, Ok(true)) {
            self.publish_staged_encounter(staged, states, map, coffin, Some(reservation));
            UseDisposition::Committed
        } else {
            // The payment is durable. A fresh use may recover it after an
            // abandoned delivery, including when its identity write committed.
            if matches!(
                delivery,
                Ok(false) | Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
            ) && let Ok(mut pending) = self.states.quest_callbacks.records.lock()
            {
                pending.remove(&session);
            }
            UseDisposition::Rejected
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn preflight_personal_quest_encounter(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
        cause: QuestCause,
        projection: Option<&QuestCallbackProjection>,
    ) -> UseDisposition {
        self.quest_encounter(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            expected_revision,
            after,
            true,
            cause,
            None,
            projection,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn quest_encounter<'owner>(
        &self,
        runtime: &'owner mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
        preflight: bool,
        cause: QuestCause,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
        projection: Option<&QuestCallbackProjection>,
        staged_source_boss: Option<&mut Option<StagedSourceBoss<'owner>>>,
    ) -> UseDisposition {
        let Some(encounter) = &callback.effects.encounter else {
            return UseDisposition::Rejected;
        };
        let deployment = callback.effects.encounter_deployment.as_ref();
        let in_place = matches!(deployment, Some(EncounterDeployment::InPlace { .. }));
        let solo_timer = encounter.timing.filter(|timing| timing.eject_to.is_some());
        if staged_source_boss.is_some()
            && deployment.is_none()
            && (encounter.timing.is_some()
                || (encounter.phase.is_none()
                    && VampireCoffinKind::for_callback(&callback.key).is_none()))
        {
            return UseDisposition::Rejected;
        }
        if preflight && callback.has_personal_state() {
            if !callback.requires_world_admission {
                return UseDisposition::Rejected;
            }
            if encounter.timing.is_some() && solo_timer.is_none() {
                // A timed personal trial schedules only after its durable receipt.
                // Preflight checks the same guards without reserving a timer.
                let ready = oteryn_gameplay_quests::quest::world_callbacks::personal_trial::admitted(
                    callback,
                )
                    || (callback.starts_merchant_wave() && projection.is_some());
                let ready = ready
                    && encounter.players.is_empty()
                    && states.get(runtime, actor, session).is_some_and(|state| {
                        state.character_facts().level >= encounter.minimum_level
                    })
                    && self.personal_trial_ready(runtime, callback, key);
                return if ready {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                };
            }
        }
        if callback.has_personal_state() && !preflight && reservation.is_none() {
            return UseDisposition::Rejected;
        }
        let now = self.owner_now().get();
        let Ok(visits) = self.states.quest_callbacks.encounters.lock() else {
            return UseDisposition::Rejected;
        };
        if visits.iter().any(|visit| {
            visit.lease.is_some()
                && visit.active(runtime, now)
                && encounter.overlaps_room(&visit.room)
        }) {
            return UseDisposition::Occupied;
        }
        drop(visits);
        if encounter.timing.is_some() && solo_timer.is_none() {
            return self.schedule_timed_quest_encounter(
                runtime,
                states,
                actor,
                session,
                map,
                callback,
                key,
                expected_revision,
                after,
                projection,
            );
        }
        let recovery = if let Some(recovery) = callback.effects.encounter_recovery {
            let Some(native) = self
                .active_generation
                .and_then(|active| active.native_gameplay())
            else {
                return UseDisposition::Rejected;
            };
            if native.install_companion_policies(runtime).is_err()
                || self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: i32::from(recovery.return_to.x),
                        y: i32::from(recovery.return_to.y),
                        z: i32::from(local(recovery.return_to).floor),
                    },
                ) != Ok(CollisionClass::Walkable)
            {
                return UseDisposition::NotPossible;
            }
            Some(VisitRecovery {
                source: callback.key.clone(),
                quest: callback.quest.clone(),
                due_us: self
                    .owner_now()
                    .get()
                    .saturating_add(u64::from(recovery.timeout_ms) * 1_000),
                defeated: false,
                return_to: local(recovery.return_to),
            })
        } else {
            None
        };
        if solo_timer.is_some()
            && self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_none_or(|native| native.install_companion_policies(runtime).is_err())
        {
            return UseDisposition::Rejected;
        }
        let Ok(census) = runtime.positioned_melee_census() else {
            return UseDisposition::Rejected;
        };
        let group = encounter.group_lease.as_ref();
        let mut lease = group.map(|group| RoomLease {
            source: key,
            deadline: now.saturating_add(u64::from(group.duration_ms) * 1000),
            scope: runtime.encounter_owner_scope(),
            content: runtime.content_pin().server_artifact_digest(),
            completion: None,
        });
        let has_phase = encounter.phase.is_some()
            || encounter.sequence.is_some()
            || group.is_some_and(|group| !group.boss_forms.is_empty());
        let personal_entry = callback.personal_room_entry().map(local);
        if group.is_none()
            && census.iter().any(|(who, pos, occupant_session)| {
                occupant_session.is_some()
                    && room_contains(encounter, pos.position())
                    && !((in_place || Some(pos.position()) == personal_entry)
                        && *who == actor
                        && *occupant_session == Some(session))
            })
        {
            return UseDisposition::Occupied;
        }
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let mut players = Vec::new();
        let mut proofs = Vec::new();
        let mut members = Vec::new();
        if let Some(deployment) = deployment {
            for &(who, expected, member_session) in &census {
                let Some(member_session) = member_session else {
                    continue;
                };
                let Some(at) = native(expected.position()) else {
                    continue;
                };
                let at = Position {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                };
                if in_place
                    && who == actor
                    && member_session == session
                    && room_contains(encounter, expected.position())
                {
                    members.push((who, expected, member_session, None));
                } else if let Some(to) = deployment.destination(at) {
                    members.push((who, expected, member_session, Some(to)));
                }
            }
            if members.len() > 16 {
                return UseDisposition::Exhausted;
            }
        } else if let Some(group) = group {
            members.extend(census.iter().filter_map(|&(who, position, session)| {
                let session = session?;
                let at = native(position.position())?;
                group
                    .contains(Position {
                        x: at.x,
                        y: at.y,
                        floor: at.floor,
                    })
                    .then_some((who, position, session, Some(group.arrival)))
            }));
        } else {
            for member in &encounter.players {
                let mut occupants = census
                    .iter()
                    .filter(|(_, pos, _)| pos.position() == local(member.from));
                let Some(&(who, expected, Some(member_session))) = occupants.next() else {
                    if encounter.phase.is_some() {
                        continue;
                    }
                    return UseDisposition::Rejected;
                };
                if occupants.next().is_some() {
                    return UseDisposition::Rejected;
                }
                members.push((who, expected, member_session, Some(member.to)));
            }
        }
        let mut participants = Vec::new();
        for (who, expected, member_session, destination) in members {
            if states.is_dead(who)
                || !states.spell_idle(runtime, who, member_session)
                || states
                    .get(runtime, who, member_session)
                    .is_none_or(|state| state.character_facts().level < encounter.minimum_level)
                || runtime.bound_attacker_lease(who, member_session).is_err()
                || !self.states.player_trades.physical(member_session, None)
                || (self.has_pending_quest_callback(member_session)
                    && !(member_session == session
                        && who == actor
                        && !self.states.grizzly_boss.has_pending(session)
                        && self
                            .states
                            .quest_callbacks
                            .soul_rewards
                            .lock()
                            .is_ok_and(|pending| !pending.contains_key(&session))
                        && self
                            .states
                            .quest_callbacks
                            .records
                            .lock()
                            .is_ok_and(|pending| {
                                pending.get(&session).is_some_and(|record| {
                                    pending_encounter_matches(
                                        record,
                                        actor,
                                        member_session,
                                        expected,
                                        &callback.key,
                                        key,
                                        expected_revision,
                                        cause,
                                    )
                                })
                            })
                        || deployment.is_some()
                            && self
                                .states
                                .quest_callbacks
                                .records
                                .lock()
                                .is_ok_and(|pending| {
                                    pending.get(&session).is_some_and(|record| {
                                        record.actor == actor
                                            && record.cause == cause
                                            && record.callback == callback.key
                                            && record.participants.contains(&member_session)
                                    })
                                })))
            {
                return UseDisposition::Rejected;
            }
            if encounter.phase
                == Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::KingZelos)
                && !self.zelos_eligible(member_session)
            {
                return UseDisposition::Rejected;
            }
            participants.push((who, member_session));
            let Some(destination) = destination else {
                continue;
            };
            if let Some((stage, _)) = encounter
                .phase
                .as_ref()
                .and_then(oteryn_gameplay_quests::quest::podzilla::room)
                && !self.states.quest_sessions.lock().is_ok_and(|sessions| {
                    sessions
                        .get(&member_session)
                        .and_then(|session| session.copy.as_ref())
                        .and_then(|copy| copy.read_tracks(self.quest_catalogue.as_deref()?))
                        .is_some_and(|tracks| {
                            tracks.get(oteryn_gameplay_quests::quest::podzilla::TRACK)
                                == Some(&stage)
                        })
                })
            {
                return UseDisposition::Rejected;
            }
            let blocked =
                super::super::pvp_live::pz_blocked(states, who, member_session, self.owner_now());
            // Court Warlock requires a clear centre before the party relocates.
            if encounter.phase
                == Some(
                    oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::CourtWarlock,
                )
                && crate::map::floor::prepare_quest_callback_teleport(
                    runtime,
                    &self.movement_cells,
                    who,
                    member_session,
                    expected,
                    local(destination),
                    blocked,
                    &closed,
                )
                .is_err()
            {
                return UseDisposition::NotPossible;
            }
            // Source phase parties can share an arrival tile while still
            // qualifying voluntary movement and protection-zone access.
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_member(
                runtime,
                &self.movement_cells,
                who,
                member_session,
                expected,
                local(destination),
                blocked,
                &closed,
                encounter.phase.is_some() || deployment.is_some() || group.is_some(),
            ) else {
                return UseDisposition::NotPossible;
            };
            players.push((who, member_session, expected));
            proofs.push(proof);
        }
        if !participants.contains(&(actor, session)) {
            return UseDisposition::Rejected;
        }
        if encounter.phase == Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::SecretLibrary)
            && !self.states.quest_sessions.lock().is_ok_and(|sessions| {
                players.iter().all(|(_, session, _)| {
                    sessions.get(session).and_then(|state| state.copy.as_ref()).is_some_and(|copy| {
                        let tracks = copy.tracks();
                        if callback.key.ends_with("/oberon") {
                            return tracks.get("oteryn:quest-progress/quest/u11_80/the_secret_library/falcon_bastion/killing_bosses")
                                .is_some_and(|&value| value >= 5)
                                || tracks.get("oteryn:quest-progress/chosen/secret-library/stage").is_some_and(|&value| value >= 7);
                        }
                        let open = tracks.get("oteryn:quest-progress/quest/u11_80/the_secret_library/library/monument_open") == Some(&1)
                            || tracks.get("oteryn:quest-progress/chosen/secret-library/access") == Some(&1);
                        open && (!callback.key.ends_with("/finale") || [
                            "oteryn:quest-progress/quest/u11_80/the_secret_library/library/ghulosh_defeated",
                            "oteryn:quest-progress/quest/u11_80/the_secret_library/library/gorzindel_defeated",
                            "oteryn:quest-progress/quest/u11_80/the_secret_library/library/lokathmor_defeated",
                            "oteryn:quest-progress/quest/u11_80/the_secret_library/library/mazzinor_defeated",
                        ].iter().all(|key| tracks.get(*key) == Some(&1)))
                    })
                })
            })
        {
            return UseDisposition::Rejected;
        }
        if encounter.skirmish.is_some()
            && encounter.players.first().is_none_or(|first| {
                !players.iter().any(|(who, s, at)| {
                    *who == actor && *s == session && at.position() == local(first.from)
                })
            })
        {
            return UseDisposition::Rejected;
        }
        let sequence_participants = if let Some(sequence) = &encounter.sequence {
            if self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_none_or(|native| native.install_companion_policies(runtime).is_err())
            {
                return UseDisposition::Rejected;
            }
            let party: Vec<_> = players
                .iter()
                .map(|(actor, session, _)| (*actor, *session))
                .collect();
            let Ok(participants) =
                super::super::encounter_phases::sequence::admit(self, runtime, &party, sequence)
            else {
                return UseDisposition::Rejected;
            };
            let walkable = |position: Position| {
                self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: i32::from(position.x),
                        y: i32::from(position.y),
                        z: -i32::from(position.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
            };
            if !walkable(sequence.timeout_exit)
                || !walkable(sequence.victory_exit)
                || sequence
                    .waves
                    .iter()
                    .flat_map(|wave| &wave.monsters)
                    .any(|monster| {
                        !walkable(monster.position)
                            || runtime.companion_policy(&monster.creature).is_err()
                    })
            {
                return UseDisposition::NotPossible;
            }
            Some(participants)
        } else {
            None
        };
        // The mainland spawn owns Koshei's lifecycle. An authored admission
        // may bind the live native defender from that exact source cell.
        let native_koshei = if callback.key == TOMB_ENTRY {
            let defender = match koshei_defender(runtime, encounter, &census) {
                Ok(defender) => defender,
                Err(disposition) => return disposition,
            };
            if self
                .states
                .quest_callbacks
                .encounters
                .lock()
                .map_or(true, |visits| {
                    visits.iter().any(|visit| {
                        visit.creatures.contains(&defender) && visit.active(runtime, now)
                    })
                })
            {
                return UseDisposition::Occupied;
            }
            Some(defender)
        } else {
            None
        };
        let mut monsters = Vec::new();
        let source_forces_spawn = matches!(
            &encounter.phase,
            Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::Rebirth(_))
        );
        for (index, monster) in encounter.monsters.iter().enumerate() {
            let at = local(monster.position);
            let spawn_cell = tile(monster.position);
            let admissible = if source_forces_spawn {
                map.overlay
                    .base()
                    .tile(spawn_cell.x, spawn_cell.y, spawn_cell.floor)
                    .is_some()
                    && !map.facts.house_tile(spawn_cell)
            } else {
                self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
                    && !map
                        .facts
                        .quest_callback_blocked(map.overlay.base(), spawn_cell, false)
            };
            if !admissible
                || census
                    .iter()
                    .any(|(who, pos, _)| pos.position() == at && Some(*who) != native_koshei)
            {
                return UseDisposition::Occupied;
            }
            if native_koshei.is_some() {
                continue;
            }
            let creature = if monster.alternatives.is_empty() {
                monster.creature.as_str()
            } else {
                let QuestCause::Step(step) = cause else {
                    return UseDisposition::Rejected;
                };
                // The server-owned movement occurrence selects one boss consistently on replay.
                let choice = oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw(
                    *step.game_session_id().as_bytes(),
                    step.command_id().get(),
                    *b"PirateBossChoice",
                    1,
                    1 + monster.alternatives.len() as u64,
                );
                let Some(selected) = choice.and_then(|index| {
                    std::iter::once(&monster.creature)
                        .chain(&monster.alternatives)
                        .nth(index as usize)
                }) else {
                    return UseDisposition::Rejected;
                };
                selected.as_str()
            };
            let Ok(policy) = runtime.companion_policy(creature) else {
                return UseDisposition::Rejected;
            };
            if encounter.delayed_link_ms().is_none() || index == 0 {
                monsters.push((creature, policy.maximum_health, at));
            }
        }
        let mut solo_deadline = if let Some(timing) = solo_timer {
            let Some(exit) = timing.eject_to else {
                return UseDisposition::Rejected;
            };
            let exit = local(exit);
            if self.movement_cells.index().lookup(
                self.movement_cells.scope(),
                LogicalCell {
                    x: exit.x,
                    y: exit.y,
                    z: i32::from(exit.floor),
                },
            ) != Ok(CollisionClass::Walkable)
            {
                return UseDisposition::NotPossible;
            }
            let Some(due) = self
                .owner_now()
                .get()
                .checked_add(u64::from(timing.reset_after_ms) * 1_000)
            else {
                return UseDisposition::Exhausted;
            };
            let Some(revision) = expected_revision.checked_add(1) else {
                return UseDisposition::Exhausted;
            };
            let Ok(mut pending) = self.states.quest_callbacks.timed.lock() else {
                return UseDisposition::Rejected;
            };
            if pending
                .iter()
                .any(|active| active.holds_source_key(key) || active.overlaps_solo_room(encounter))
            {
                return UseDisposition::Occupied;
            }
            if pending.len() >= super::timed_encounter::MAX_TIMED_ENCOUNTERS
                || pending.try_reserve(1).is_err()
            {
                return UseDisposition::Exhausted;
            }
            Some((pending, due, revision))
        } else {
            None
        };
        if preflight {
            let result = if encounter.phase.is_some() || native_koshei.is_some() {
                runtime.preflight_quest_encounter_with_phase(proofs, &monsters)
            } else {
                runtime.preflight_quest_encounter_entry(proofs, &monsters)
            };
            return if result.is_ok() {
                UseDisposition::Committed
            } else {
                UseDisposition::Occupied
            };
        }
        let party = participants;
        let scoped_hash = self.quest_catalogue.as_deref().and_then(|catalogue| {
            let bindings = catalogue.authored_bindings()?;
            bindings.quests.iter().find(|quest| quest.stages.iter().any(|stage|
                matches!(&stage.trigger, oteryn_gameplay_quests::quest::authored_bindings::Trigger::MapUse { callback: source } | oteryn_gameplay_quests::quest::authored_bindings::Trigger::StepIn { callback: source }
                    if source.as_ref() == callback))
                && quest.stages.iter().any(|stage|
                    matches!(&stage.trigger, oteryn_gameplay_quests::quest::authored_bindings::Trigger::Kill { counter }
                        if counter.encounter_source.as_deref() == Some(callback.key.as_str()))))
                .and_then(|quest| catalogue.definition_hash(&quest.quest))
        });
        let attack = if scoped_hash.is_some() {
            match self.states.attack.try_lock() {
                Ok(attack) => Some(attack),
                Err(_) => return UseDisposition::Rejected,
            }
        } else {
            None
        };
        let mut capture = if let Some(attack) = attack.as_ref() {
            match attack.kills().1.lock() {
                Ok(capture) => Some(capture),
                Err(_) => return UseDisposition::Rejected,
            }
        } else {
            None
        };
        let native_claim = if native_koshei.is_some() {
            let Some(claim) = KosheiVisitClaim::new(runtime, actor, session) else {
                return UseDisposition::Rejected;
            };
            Some(Arc::new(claim))
        } else {
            None
        };
        let prepared = if let (Some(capture), Some(hash)) = (capture.as_mut(), scoped_hash) {
            match capture.prepare_encounter(
                runtime,
                &callback.key,
                hash,
                &party,
                native_claim.clone(),
            ) {
                Ok(prepared) => Some(prepared),
                Err(_) => return UseDisposition::Rejected,
            }
        } else {
            None
        };
        let credits = if encounter.phase
            == Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::KingZelos)
        {
            // Grave Danger uses its own native damage-contributor quest objectives.
            Some(Vec::new())
        } else if encounter.phase.is_some() {
            let Ok(credits) =
                super::super::grizzly_kills::capture_encounter_admission(self, runtime, &party)
            else {
                return UseDisposition::Rejected;
            };
            Some(credits)
        } else {
            has_phase.then(Vec::new)
        };
        let mut phases = if has_phase {
            let active = if group.is_some_and(|group| !group.boss_forms.is_empty()) {
                states
                    .encounter_phases
                    .reserve_boss_forms(runtime, key, now)
            } else {
                states
                    .encounter_phases
                    .reserve(runtime, states, key, encounter, now)
            };
            let Ok(active) = active else {
                return UseDisposition::Occupied;
            };
            Some(active)
        } else {
            None
        };
        let mut visits = if native_koshei.is_some()
            || ((phases.is_none() || lease.is_some()) && !monsters.is_empty())
        {
            let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
                return UseDisposition::Rejected;
            };
            if visits
                .iter()
                .filter(|visit| {
                    visit.follow_up.is_some()
                        || visit.recovery.is_some()
                        || visit.active(runtime, now)
                })
                .count()
                >= super::timed_encounter::MAX_TIMED_ENCOUNTERS
                || visits.try_reserve(1).is_err()
            {
                return UseDisposition::Exhausted;
            }
            Some(visits)
        } else {
            None
        };
        let capture_required = prepared.is_some();
        let native_defenders = native_koshei.into_iter().collect::<Vec<_>>();
        let bind = |runtime: &mut ChannelRuntimeV1, actors: &[ExactActorRef]| {
            let actors = if native_defenders.is_empty() {
                actors
            } else {
                &native_defenders
            };
            let roster = if capture_required {
                Some(oteryn_gameplay_entities::carrier::encounter_access::EncounterDefenders::from_admission(
                        party.iter().map(|(actor, _)| *actor).collect(), actors.to_vec(),
                    )?)
            } else {
                None
            };
            credits
                .or_else(|| sequence_participants.as_ref().map(|_| Vec::new()))
                .map(|credits| {
                    super::super::encounter_phases::bind(
                        runtime,
                        encounter,
                        &callback.key,
                        key,
                        actors,
                        &party,
                        credits,
                        sequence_participants,
                        self.movement_cells().clone(),
                        self.owner_now().get(),
                    )
                })
                .transpose()
                .map(|phase| PreparedPhase {
                    phase,
                    actors: actors.to_vec(),
                    roster,
                })
        };
        // The timed return belongs to the exact STEP that entered the room.
        let room_return = if let Some(delay) = encounter.return_after_ms {
            let Ok(Some(exit)) = STEP_ORIGIN.try_with(|position| *position) else {
                return UseDisposition::Rejected;
            };
            Some(RoomReturn {
                due: self
                    .owner_now()
                    .get()
                    .saturating_add(u64::from(delay) * 1_000),
                exit,
                scope: runtime.encounter_owner_scope(),
            })
        } else {
            None
        };
        if let Some(staged) = staged_source_boss {
            let native_scope = runtime.encounter_owner_scope();
            let result = if in_place {
                runtime.stage_quest_encounter_in_place(proofs, &monsters, bind)
            } else {
                runtime.stage_quest_encounter_with_phase(proofs, &monsters, bind)
            };
            let Ok(native) = result else {
                return UseDisposition::Rejected;
            };
            let capture = prepared.zip(attack.as_ref()).map(|(prepared, attack)| {
                EncounterCreditPublication {
                    cache: attack.kills().1.clone(),
                    prepared,
                }
            });
            *staged = Some(StagedSourceBoss {
                native,
                players,
                capture,
                visit: visits.as_ref().map(|_| EncounterVisit {
                    room_return: None,
                    room: encounter.clone(),
                    participants: party,
                    creatures: Vec::new(),
                    native_claim,
                    recovery,
                    lease,
                    follow_up: match deployment {
                        Some(EncounterDeployment::InPlace { on_clear, .. }) => on_clear.clone(),
                        _ => None,
                    },
                    defeated: Vec::new(),
                    deadline: None,
                    scope: native_scope,
                }),
            });
            return UseDisposition::Committed;
        }
        let project = || {
            map.facts
                .apply_quest_callback(key, expected_revision, after, &[], &[], false, None)
        };
        let result = if group.is_some() {
            runtime.commit_quest_group_encounter(proofs, &monsters, bind, project)
        } else {
            runtime.commit_quest_encounter_with_phase(proofs, &monsters, bind, project)
        };
        let Ok((
            snapshots,
            PreparedPhase {
                phase,
                actors,
                roster,
            },
        )) = result
        else {
            return UseDisposition::Rejected;
        };
        if let (Some(capture), Some(prepared), Some(roster)) = (capture.as_mut(), prepared, roster)
        {
            capture.publish_encounter(prepared, roster);
        }
        if let (Some(phases), Some(phase)) = (&mut phases, phase) {
            if let Some(lease) = &mut lease {
                lease.completion = phase.boss_forms_completion();
            }
            phases.push(phase);
        }
        drop(phases);
        if let Some(visits) = &mut visits {
            visits.retain(|visit| {
                visit.follow_up.is_some() || visit.recovery.is_some() || visit.active(runtime, now)
            });
            visits.push(EncounterVisit {
                room_return,
                room: encounter.clone(),
                participants: party,
                creatures: actors.clone(),
                native_claim,
                recovery,
                lease,
                follow_up: None,
                defeated: Vec::new(),
                deadline: encounter.visit_timeout.map(|timeout| {
                    self.owner_now()
                        .get()
                        .saturating_add(u64::from(timeout.seconds) * 1_000_000)
                }),
                scope: runtime.encounter_owner_scope(),
            });
            states.owner_wake.notify_one();
            if encounter.visit_timeout.is_some() {
                states.owner_wake.notify_one();
            }
        }
        drop(visits);
        if let Some((pending, due, revision)) = &mut solo_deadline {
            pending.push(super::timed_encounter::TimedEncounter::solo_room(
                runtime,
                map,
                callback,
                key,
                *revision,
                (actor, session),
                *due,
                actors.clone(),
            ));
            states.owner_wake.notify_one();
        }
        drop(solo_deadline);
        if native_koshei.is_none()
            && let Some(reservation) = reservation
            && let Err(disposition) = reservation.publish(runtime, actors)
        {
            return disposition;
        }
        self.project_encounter_movements(runtime, states, map, players, snapshots);
        UseDisposition::Committed
    }

    pub(super) fn zelos_eligible(&self, session: GameSessionId) -> bool {
        use oteryn_gameplay_quests::quest::{death_objectives, grave_danger};
        let Some(catalogue) = self.quest_catalogue.as_deref() else {
            return false;
        };
        let Some(objective) = death_objectives::load()
            .ok()
            .and_then(|rows| rows.iter().find(|row| row.key == grave_danger::ZELOS_DEATH))
        else {
            return false;
        };
        self.states.quest_sessions.lock().is_ok_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|entry| entry.copy.as_ref())
                .and_then(|copy| copy.read_tracks(catalogue))
                .is_some_and(|tracks| objective.active(&tracks))
        })
    }

    pub(super) fn expire_regional_visits(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
    ) {
        let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
            return;
        };
        let now = self.owner_now().get();
        visits.retain_mut(|visit| {
            let Some(timer) = &visit.room_return else {
                return true;
            };
            let scope = runtime.encounter_owner_scope();
            if timer.scope != scope {
                return timer.scope.0 != scope.0;
            }
            if now < timer.due {
                return true;
            }
            visit.creatures.retain(|actor| {
                runtime.contains_live_creature(*actor)
                    && runtime.remove_encounter_actor(*actor).is_err()
            });
            let [(actor, _)] = visit.participants.as_slice() else {
                return !visit.creatures.is_empty();
            };
            if let Ok(before) = runtime.read_actor_position(*actor)
                && room_contains(&visit.room, before.position())
                && let Ok((session, _)) = runtime.present_player_lease(*actor)
            {
                let doors = crate::map::floor::BundleDoors(&map.facts);
                let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
                    runtime,
                    self.movement_cells(),
                    *actor,
                    session,
                    before,
                    timer.exit,
                    &doors,
                ) else {
                    return true;
                };
                let Ok(after) = runtime.commit_source_step(proof) else {
                    return true;
                };
                self.project_encounter_movements(
                    runtime,
                    states,
                    map,
                    vec![(*actor, session, before)],
                    vec![after],
                );
            }
            !visit.creatures.is_empty()
        });
    }

    pub(super) fn project_encounter_movements(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        players: Vec<(ExactActorRef, GameSessionId, MovementPositionSnapshot)>,
        snapshots: Vec<MovementPositionSnapshot>,
    ) {
        for ((who, member_session, expected), snapshot) in players.into_iter().zip(snapshots) {
            states.stage_special_movement_step(
                runtime,
                map,
                who,
                member_session,
                self.owner_now().get(),
                Some(expected.position()),
                snapshot.position(),
                None,
            );
            states.stage_underwater_step(
                runtime,
                who,
                member_session,
                self.owner_now().get(),
                underwater(map, expected.position()),
                underwater(map, snapshot.position()),
            );
            if let Some(pos) = native(snapshot.position()) {
                map.facts.emit_movement_effect(pos, 11);
            }
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "compare the original actor, movement, object and command fences"
)]
fn pending_encounter_matches(
    pending: &Pending,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    callback: &str,
    key: u64,
    revision: u64,
    cause: QuestCause,
) -> bool {
    pending.actor == actor
        && pending.session == session
        && pending.expected == expected
        && pending.callback == callback
        && pending.key == key
        && pending.revision == revision
        && pending.cause == cause
}

#[cfg(test)]
#[path = "encounter_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "elemental_tests.rs"]
mod elemental_tests;
