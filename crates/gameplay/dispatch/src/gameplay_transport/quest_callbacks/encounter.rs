//! Source parties are the players standing on the exact staging tiles, not a social-party id.
use super::super::grizzly_kills::{KosheiVisitClaim, PreparedEncounter};
use super::{
    scheduler::{QuestScheduler, add_event_deadline},
    *,
};
use crate::content::{CollisionClass, LogicalCell};
use crate::map::{facts::QuestCallbackProjection, view::EntryFacts};
use oteryn_gameplay_entities::carrier::encounter_access::{
    EncounterDefenders, EncounterSpawnReservation, ReservedQuestEncounter,
};
use oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY;
use std::sync::Arc;

mod cannon_window;
pub(in crate::gameplay_transport) mod escape_sources;
mod mimar;
mod mimar_souls;
mod moonsnow;
pub(super) mod thalassara_access;
mod timira_waves;

const CRADLE_BATTLE_LEVER: &str = "oteryn:quest-callback/cradle-of-monsters-battle-lever";
const PIRATE_LOWER_DECK: &str = "oteryn:quest-callback/authored-pirate-voyage/lower-deck";

pub(super) struct PreparedPhase {
    phase: Option<super::super::encounter_phases::ActivePhase>,
    actors: Vec<ExactActorRef>,
    roster: Option<EncounterDefenders>,
    moonsnow: Option<moonsnow::Attempt>,
    mimar: Option<mimar::Attempt>,
    maior: Option<super::maior::Attempt>,
    timira: Option<super::timira::Ending>,
    access: Option<thalassara_access::Access>,
    phosphorus: Option<super::phosphorus::Trial>,
}

type EncounterPlayer = (ExactActorRef, GameSessionId, MovementPositionSnapshot);
type EncounterCensus = [(
    ExactActorRef,
    MovementPositionSnapshot,
    Option<GameSessionId>,
)];

pub(super) struct ReservedEncounter {
    pub(super) slots: EncounterSpawnReservation,
    players: Vec<EncounterPlayer>,
}

enum PaidEncounter<'a> {
    Reserve(&'a mut Option<ReservedEncounter>),
    Hold(&'a mut Option<ReservedSourceBoss>),
    Publish {
        players: &'a [EncounterPlayer],
        actors: Option<&'a [ExactActorRef]>,
        lever: &'a mut Option<crate::map::facts::SourceBossLeverProjection>,
    },
}

pub(super) fn koshei_defender(
    runtime: &ChannelRuntimeV1,
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    census: &EncounterCensus,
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

pub(super) struct ReservedSourceBoss {
    pub(super) native: ReservedQuestEncounter,
    pub(super) players: Vec<EncounterPlayer>,
}

pub(in crate::gameplay_transport) fn room_contains(
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    at: MovementLocalPosition,
) -> bool {
    bounds_contain(encounter.room_min, encounter.room_max, at)
}

fn bounds_contain(
    min: oteryn_gameplay_quests::quest::world_callbacks::Position,
    max: oteryn_gameplay_quests::quest::world_callbacks::Position,
    at: MovementLocalPosition,
) -> bool {
    at.floor == -i16::from(min.floor)
        && (i32::from(min.x)..=i32::from(max.x)).contains(&at.x)
        && (i32::from(min.y)..=i32::from(max.y)).contains(&at.y)
}

tokio::task_local! {
    pub(super) static STEP_ORIGIN: Option<MovementLocalPosition>;
}

type EncounterScope = (
    crate::foundation::RuntimeScopeRefV1,
    crate::foundation::ScopeOwnershipGeneration,
);

struct RoomReturn {
    exit: MovementLocalPosition,
    entrant: (ExactActorRef, GameSessionId),
    party: Vec<(ExactActorRef, GameSessionId, u64)>,
    lease_generation: u64,
    scope: EncounterScope,
}

struct EncounterVisit {
    abandonment_scope: Option<EncounterScope>,
    room: oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    participants: Vec<(ExactActorRef, GameSessionId)>,
    creatures: Vec<ExactActorRef>,
    native_claim: Option<Arc<KosheiVisitClaim>>,
    moonsnow: Option<moonsnow::Attempt>,
    mimar: Option<mimar::Attempt>,
    timira_wave: Option<timira_waves::Wave>,
    access: Option<thalassara_access::Access>,
    phosphorus: bool,
}

struct ReturningVisit {
    visit: EncounterVisit,
    timer: RoomReturn,
}

#[derive(Default)]
pub(super) struct EncounterVisits {
    live: Vec<EncounterVisit>,
    returns: QuestScheduler<ReturningVisit>,
}

impl EncounterVisits {
    fn iter(&self) -> impl Iterator<Item = &EncounterVisit> {
        self.live
            .iter()
            .chain(self.returns.iter().map(|pending| &pending.visit))
    }

    pub(super) fn next_due_us(&self) -> Option<u64> {
        self.returns
            .next_due_us()
            .into_iter()
            .chain(
                self.returns
                    .iter()
                    .filter_map(|entry| entry.visit.mimar.as_ref()?.next_due_us()),
            )
            .chain(self.returns.iter().filter_map(|entry| {
                entry
                    .visit
                    .timira_wave
                    .as_ref()
                    .map(timira_waves::Wave::next_due)
            }))
            .chain(
                self.returns
                    .iter()
                    .filter_map(|entry| entry.visit.access.as_ref()?.next_due()),
            )
            .min()
    }

    fn expire_returns(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        mut eject: impl FnMut(&mut ChannelRuntimeV1, EncounterPlayer, MovementLocalPosition) -> bool,
    ) {
        let scope = runtime.encounter_owner_scope();
        self.returns.run_due(
            now,
            |pending| pending.timer.scope.0 != scope.0 || pending.timer.scope == scope,
            |deadline, pending| {
                (pending.timer.scope != scope || pending.expire(runtime, &mut eject))
                    .then_some(deadline)
            },
        );
    }
}

impl EncounterVisit {
    fn active(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.native_claim
            .as_ref()
            .is_none_or(|claim| claim.holds(runtime))
            && self
                .creatures
                .iter()
                .any(|actor| runtime.contains_live_creature(*actor))
    }

    fn contains_position(&self, at: MovementLocalPosition) -> bool {
        room_contains(&self.room, at)
            || (self.mimar.is_some() && mimar::upper_floor(at))
            || (self.phosphorus && super::phosphorus::admits_arena(at))
            || self
                .moonsnow
                .as_ref()
                .is_some_and(|attempt| attempt.contains_escape_corridor(at))
    }

    fn same_room(&self, encounter: &world_callbacks::Encounter) -> bool {
        self.room.room_min == encounter.room_min && self.room.room_max == encounter.room_max
    }

    fn remove_live_defenders(&mut self, runtime: &mut ChannelRuntimeV1) {
        self.creatures.retain(|actor| {
            runtime.contains_live_creature(*actor)
                && runtime.remove_encounter_actor(*actor).is_err()
        });
    }

    fn retain_after_departure(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) -> bool {
        let Some(scope) = self.abandonment_scope else {
            return true;
        };
        let current_scope = runtime.encounter_owner_scope();
        if scope.0 != current_scope.0 {
            return true;
        }
        // A living, positioned actor keeps the current visit during reconnect grace.
        if scope == current_scope
            && self.participants.iter().any(|(actor, _)| {
                !states.is_dead(*actor)
                    && runtime
                        .read_actor_position(*actor)
                        .is_ok_and(|at| self.contains_position(at.position()))
            })
        {
            return true;
        }
        self.remove_live_defenders(runtime);
        !self.creatures.is_empty()
    }
}

impl ReturningVisit {
    fn expire(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        eject: &mut impl FnMut(&mut ChannelRuntimeV1, EncounterPlayer, MovementLocalPosition) -> bool,
    ) -> bool {
        self.visit.remove_live_defenders(runtime);
        let Ok(census) = runtime.positioned_melee_census() else {
            return true;
        };
        let mut needs_retry = !self.visit.creatures.is_empty();
        let entrants = if self.timer.party.is_empty() {
            vec![(
                self.timer.entrant.0,
                self.timer.entrant.1,
                self.timer.lease_generation,
            )]
        } else {
            self.timer.party.clone()
        };
        for (actor, session, lease_generation) in entrants {
            if let Some((_, before, _)) = census.iter().find(|(who, before, occupant)| {
                *who == actor
                    && *occupant == Some(session)
                    && self.visit.contains_position(before.position())
            }) {
                match runtime.present_player_lease(actor) {
                    Ok((current, lease))
                        if current == session && lease.generation() == lease_generation =>
                    {
                        needs_retry |= !eject(runtime, (actor, session, *before), self.timer.exit);
                    }
                    Ok(_) => {}
                    Err(_) => needs_retry = true,
                }
            }
        }
        needs_retry
    }
}

impl PendingCallbacks {
    pub(super) fn permits_thalassara_gate(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        callback: &str,
    ) -> bool {
        callback != thalassara_access::PORTAL
            || self.encounters.lock().is_ok_and(|visits| {
                visits.returns.iter().any(|pending| {
                    pending.timer.scope == runtime.encounter_owner_scope()
                        && pending.visit.participants.contains(&(actor, session))
                        && pending
                            .visit
                            .access
                            .as_ref()
                            .is_some_and(thalassara_access::Access::opened)
                })
            })
    }

    fn boss_room_occupied(
        &self,
        runtime: &ChannelRuntimeV1,
        encounter: &world_callbacks::Encounter,
        census: &EncounterCensus,
        entrant: (ExactActorRef, GameSessionId, Option<MovementLocalPosition>),
    ) -> bool {
        let (actor, session, personal_entry) = entrant;
        let [min, max] = encounter
            .spectator_bounds
            .unwrap_or([encounter.room_min, encounter.room_max]);
        census.iter().any(|(who, pos, occupant_session)| {
            occupant_session.is_some()
                && bounds_contain(min, max, pos.position())
                && !(Some(pos.position()) == personal_entry
                    && *who == actor
                    && *occupant_session == Some(session))
        }) || self.encounters.lock().map_or(true, |visits| {
            let scope = runtime.encounter_owner_scope();
            visits.returns.iter().any(|pending| {
                pending.timer.scope == scope
                    && pending.visit.same_room(encounter)
                    && pending.visit.active(runtime)
            })
        })
    }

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
                && visit.active(runtime)
            {
                claim.retire(runtime, actor, session);
            }
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn encounter_blocks_channel_switch(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        if self.states.grizzly_boss.has_pending(session) {
            return true;
        }
        let callbacks = &self.states.quest_callbacks;
        if callbacks.encounters.lock().map_or(true, |visits| {
            visits.iter().any(|visit| {
                visit.participants.contains(&(actor, session))
                    && visit.contains_position(position)
                    && visit.active(runtime)
            })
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
            None,
        )
    }

    pub(super) fn stage_source_boss(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        source: &super::court_warlock::SourceBossUse<'_>,
    ) -> Result<ReservedSourceBoss, UseDisposition> {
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
            Some(PaidEncounter::Hold(&mut staged)),
            None,
        );
        staged.ok_or(disposition)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn publish_reserved_encounter(
        &self,
        reserved: ReservedEncounter,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        after: EntryFacts,
        cause: QuestCause,
        lever: crate::map::facts::SourceBossLeverProjection,
        personal: Option<&mut personal_encounter::Reservation<'_>>,
    ) -> UseDisposition {
        let mut lever = Some(lever);
        reserved
            .slots
            .publish(runtime, |runtime, actors| {
                self.quest_encounter(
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
                    personal,
                    None,
                    Some(PaidEncounter::Publish {
                        players: &reserved.players,
                        actors: Some(actors),
                        lever: &mut lever,
                    }),
                    Some(&reserved.players),
                )
            })
            .unwrap_or(UseDisposition::StaleState)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn publish_paid_boss_projection(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        source: &super::court_warlock::SourceBossUse<'_>,
        players: &[EncounterPlayer],
        lever: &mut Option<crate::map::facts::SourceBossLeverProjection>,
    ) -> UseDisposition {
        self.quest_encounter(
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
            Some(PaidEncounter::Publish {
                players,
                actors: None,
                lever,
            }),
            Some(players),
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the spawn retains the exact world and Character proofs"
    )]
    pub(super) async fn deliver_coffin(
        &self,
        mut runtime_guard: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        mut states_guard: tokio::sync::MutexGuard<'_, ChannelSpellStates>,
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
        let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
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
            Some(PaidEncounter::Reserve(&mut staged)),
            None,
        );
        let Some(reserved) = staged else {
            return disposition;
        };
        let [count] = reserved.slots.actors() else {
            return UseDisposition::Rejected;
        };
        let count = *count;
        drop(states_guard);
        drop(runtime_guard);
        #[cfg(test)]
        if let Ok(barrier) = super::PRE_SOURCE_BOSS_CHARGE.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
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
                |previous| async move {
                    let runtime = self.runtime.lock().await;
                    runtime.contains_live_creature(previous)
                        || runtime.corpse_projection_pinned(previous)
                },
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
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            // The durable delivery row owns recovery even if the live publication conflicts.
            if let Ok(mut records) = self.states.quest_callbacks.records.lock()
                && records
                    .get(&session)
                    .is_some_and(|record| record.cause == cause && record.actor == actor)
            {
                records.remove(&session);
            }
            if !states.current_cooldown_transport(actor, session, fence.connection_generation.get())
                || !runtime
                    .bound_attacker_lease(actor, session)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
            {
                reserved.slots.cancel(&mut runtime);
                return UseDisposition::StaleState;
            }
            self.publish_reserved_encounter(
                reserved,
                &mut runtime,
                &mut states,
                actor,
                session,
                map,
                callback,
                key,
                expected,
                after,
                cause,
                coffin,
                Some(reservation),
            )
        } else {
            reserved.slots.cancel(&mut *self.runtime.lock().await);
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
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn quest_encounter(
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
        staged_source_boss: Option<PaidEncounter<'_>>,
        paid_players: Option<&[EncounterPlayer]>,
    ) -> UseDisposition {
        let Some(encounter) = &callback.effects.encounter else {
            return UseDisposition::Rejected;
        };
        if staged_source_boss.is_some()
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
            if encounter.timing.is_some() {
                // A timed personal trial schedules only after its durable receipt.
                // Preflight checks the same guards without reserving a timer.
                let ready = oteryn_gameplay_quests::quest::world_callbacks::personal_trial::admitted(
                    callback,
                )
                    || oteryn_gameplay_quests::quest::world_callbacks::spike_mound::chances(
                        callback,
                    )
                    .is_some()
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
        if encounter.timing.is_some() {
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
        let mut room_return = if let Some(delay) = encounter.return_after_ms {
            let Some(exit) = encounter
                .return_position
                .map(local)
                .or_else(|| STEP_ORIGIN.try_with(|position| *position).ok().flatten())
            else {
                return UseDisposition::Rejected;
            };
            if room_contains(encounter, exit) {
                return UseDisposition::Rejected;
            }
            let Some(deadline) = add_event_deadline(self.owner_now().get(), delay) else {
                return UseDisposition::Exhausted;
            };
            let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                return UseDisposition::Rejected;
            };
            Some((
                deadline,
                RoomReturn {
                    exit,
                    entrant: (actor, session),
                    party: Vec::new(),
                    lease_generation: lease.generation(),
                    scope: runtime.encounter_owner_scope(),
                },
            ))
        } else {
            None
        };
        let cradle = callback.key == CRADLE_BATTLE_LEVER;
        let mimar_room = oteryn_gameplay_quests::quest::make_believe::mimar_encounter(callback);
        let maior_room = oteryn_gameplay_quests::quest::make_believe::maior_encounter(callback);
        let phosphorus_room =
            oteryn_gameplay_quests::quest::make_believe::phosphorus_encounter(callback);
        let timira_lever = world_callbacks::timira_group::native_lever(callback);
        if timira_lever
            && super::timira_bonus::holds_trial(
                &self.states.quest_callbacks.timira_bonus,
                runtime,
                states,
                self.owner_now().get(),
            )
        {
            return UseDisposition::Occupied;
        }
        let native_party_lever = mimar_room || maior_room || phosphorus_room || timira_lever;
        let timira_wave = timira_waves::Wave::for_callback(&callback.key, self.owner_now().get());
        let retire_abandoned_visit = cradle
            || native_party_lever
            || callback.key == moonsnow::ENTRY
            || callback.key == PIRATE_LOWER_DECK
            || super::cook_quest::recycles_visit(&callback.key);
        if preflight && retire_abandoned_visit {
            let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
                return UseDisposition::Rejected;
            };
            // The next entrant can arrive before the periodic encounter sweep.
            visits
                .live
                .retain_mut(|visit| visit.retain_after_departure(runtime, states));
        }
        let Ok(mut census) = runtime.positioned_melee_census() else {
            return UseDisposition::Rejected;
        };
        if cradle {
            census.retain(|(actor, at, session)| {
                session.is_none()
                    || !room_contains(encounter, at.position())
                    || !states.is_dead(*actor)
            });
        }
        if preflight
            && callback.key == oteryn_gameplay_quests::quest::threatened_dreams::KROAZUR_ENTRY
            && !census.iter().any(|(_, at, session)| {
                session.is_some() && room_contains(encounter, at.position())
            })
        {
            let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
                return UseDisposition::Rejected;
            };
            let scope = runtime.encounter_owner_scope();
            // Crystal movement_kroazur_room.lua:53–64 clears the empty room
            // before the next admitted encounter, including after an early exit.
            let mut retired_defender = false;
            visits.returns.cancel_where(|pending| {
                pending.timer.scope == scope
                    && pending.visit.same_room(encounter)
                    && pending.visit.creatures.iter().copied().all(|creature| {
                        if !runtime.contains_live_creature(creature) {
                            return true;
                        }
                        let removed = runtime.remove_encounter_actor(creature).is_ok();
                        retired_defender |= removed;
                        removed
                    })
            });
            drop(visits);
            if retired_defender {
                let Ok(current) = runtime.positioned_melee_census() else {
                    return UseDisposition::Rejected;
                };
                census = current;
            }
        }
        if self.states.quest_callbacks.boss_room_occupied(
            runtime,
            encounter,
            &census,
            (actor, session, callback.personal_room_entry().map(local)),
        ) {
            return UseDisposition::Occupied;
        }
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let mut players = Vec::new();
        let mut proofs = Vec::new();
        for member in &encounter.players {
            let mut occupants = census.iter().filter(|(who, pos, session)| {
                pos.position() == local(member.from)
                    && paid_players.is_none_or(|party| {
                        session.is_some_and(|session| party.contains(&(*who, session, *pos)))
                    })
            });
            let Some(&(who, expected, Some(member_session))) = occupants.next() else {
                // Crystal party levers collect whoever stands on their staging tiles.
                if encounter.phase.is_some() || native_party_lever {
                    continue;
                }
                return UseDisposition::Rejected;
            };
            if occupants.next().is_some()
                || states.is_dead(who)
                || !states.spell_idle(runtime, who, member_session)
                || states
                    .get(runtime, who, member_session)
                    .is_none_or(|state| state.character_facts().level < encounter.minimum_level)
                || runtime.bound_attacker_lease(who, member_session).is_err()
                || !self.states.player_trades.physical(member_session, None)
                || (self.has_pending_quest_callback(member_session)
                    && !(who == actor
                        && member_session == session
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
                            })))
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
                    local(member.to),
                    blocked,
                    &closed,
                )
                .is_err()
            {
                return UseDisposition::NotPossible;
            }
            // Source phase parties can share an arrival tile. Cradle's census
            // already rejected living occupants, so its arrival can share a corpse's tile.
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_member(
                runtime,
                &self.movement_cells,
                who,
                member_session,
                expected,
                local(member.to),
                blocked,
                &closed,
                encounter.phase.is_some() || cradle,
            ) else {
                return UseDisposition::NotPossible;
            };
            players.push((who, member_session, expected));
            proofs.push(proof);
        }
        if !players
            .iter()
            .any(|(who, s, _)| *who == actor && *s == session)
        {
            return UseDisposition::Rejected;
        }
        let phosphorus_difficulty = if phosphorus_room && let QuestCause::Use(command) = cause {
            let Ok(selections) = self.states.quest_callbacks.phosphorus_selections.lock() else {
                return UseDisposition::Rejected;
            };
            if let Some(selection) = selections.get(&command) {
                if selection.members.len() != players.len()
                    || !players.iter().zip(&selection.members).all(
                        |((actor, session, position), member)| {
                            member.session == *session.as_bytes()
                                && member.actor_placement == actor.placement_identity()
                                && member.movement_revision == position.revision()
                                && runtime.bound_attacker_lease(*actor, *session).is_ok_and(
                                    |lease| {
                                        lease.character_id().as_bytes() == &member.character
                                            && lease.generation() == member.lease_generation
                                    },
                                )
                        },
                    )
                {
                    return UseDisposition::StaleState;
                }
                Some((selection.context, selection.difficulty))
            } else {
                None
            }
        } else {
            None
        };
        let thalassara = oteryn_gameplay_quests::quest::make_believe::THALASSARA;
        if let Some((track, lower, upper)) = [
            (maior_room, thalassara, 8, 18),
            (phosphorus_room, thalassara, 10, 18),
            (timira_lever, world_callbacks::timira_group::STORY, 9, 9),
        ]
        .into_iter()
        .find_map(|(matches, track, lower, upper)| matches.then_some((track, lower, upper)))
        {
            let Ok(sessions) = self.states.quest_sessions.lock() else {
                return UseDisposition::Rejected;
            };
            if !players.iter().all(|(_, session, _)| {
                sessions
                    .get(session)
                    .and_then(|session| session.copy.as_ref())
                    .and_then(|copy| copy.tracks().get(track))
                    .is_some_and(|stage| (lower..=upper).contains(stage))
            }) {
                return UseDisposition::Rejected;
            }
        }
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
                    visits
                        .iter()
                        .any(|visit| visit.creatures.contains(&defender) && visit.active(runtime))
                })
            {
                return UseDisposition::Occupied;
            }
            Some(defender)
        } else {
            None
        };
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
        let mut monsters = Vec::new();
        for monster in &encounter.monsters {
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
            monsters.push((creature, policy.maximum_health, at));
        }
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
        let shared_passage = super::timira_bonus::passage_party(
            &self.states.quest_callbacks.timira_bonus,
            runtime,
            (actor, session),
            callback,
        );
        let party = shared_passage.as_ref().map_or_else(
            || {
                players
                    .iter()
                    .map(|(actor, session, _)| (*actor, *session))
                    .collect()
            },
            |(_, participants, _)| participants.clone(),
        );
        let scoped_hash = self.quest_catalogue.as_deref().and_then(|catalogue| {
            use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
            let bindings = catalogue.authored_bindings()?;
            bindings.quests.iter().find(|quest| quest.stages.iter().any(|stage|
                matches!(&stage.trigger, Trigger::MapUse { callback: source } | Trigger::StepIn { callback: source }
                    if source.as_ref() == callback))
                && quest.stages.iter().any(|stage|
                    matches!(&stage.trigger, oteryn_gameplay_quests::quest::authored_bindings::Trigger::Kill { counter }
                        if counter.encounter_source.as_deref() == Some(callback.key.as_str()))))
                .and_then(|quest| catalogue.definition_hash(&quest.quest))
        });
        if (native_party_lever || shared_passage.is_some())
            && let Some((deadline, timer)) = room_return.as_mut()
        {
            if let Some((_, _, expires)) = &shared_passage {
                *deadline = *expires;
            }
            for &(actor, session) in &party {
                if let Ok(lease) = runtime.bound_attacker_lease(actor, session) {
                    timer.party.push((actor, session, lease.generation()));
                } else if native_party_lever {
                    return UseDisposition::Rejected;
                }
            }
        }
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
        let prepared: Option<PreparedEncounter> =
            if let (Some(capture), Some(hash)) = (capture.as_mut(), scoped_hash) {
                match capture.prepare_encounter(
                    runtime,
                    &callback.key,
                    hash,
                    &party,
                    native_claim.clone(),
                    (callback.key == super::timira::FIGHT && shared_passage.is_some())
                        .then_some((actor, session)),
                ) {
                    Ok(prepared) => Some(prepared),
                    Err(_) => return UseDisposition::Rejected,
                }
            } else {
                None
            };
        if native_koshei.is_some() && prepared.is_none() {
            return UseDisposition::Rejected;
        }
        let credits = if encounter.phase.is_some() {
            let Ok(credits) =
                super::super::grizzly_kills::capture_encounter_admission(self, runtime, &party)
            else {
                return UseDisposition::Rejected;
            };
            Some(credits)
        } else {
            None
        };
        let mut phases = if encounter.phase.is_some() {
            let Ok(active) =
                states
                    .encounter_phases
                    .reserve(runtime, states, key, self.owner_now().get())
            else {
                return UseDisposition::Occupied;
            };
            Some(active)
        } else {
            None
        };
        let group_transfer = if super::annihilator::owns(callback) {
            let Some(run) = super::timed_encounter::TimedEncounter::for_annihilator(
                runtime,
                map,
                callback,
                key,
                expected_revision,
                &party,
                self.owner_now().get(),
            ) else {
                return UseDisposition::Exhausted;
            };
            let Ok(mut timed) = self.states.quest_callbacks.timed.lock() else {
                return UseDisposition::Rejected;
            };
            if timed.len() >= super::timed_encounter::MAX_TIMED_ENCOUNTERS
                || timed.iter().any(|run| run.source_key() == key)
                || timed.try_reserve_one().is_err()
            {
                return UseDisposition::Exhausted;
            }
            Some((run, timed))
        } else {
            None
        };
        let has_defenders = !monsters.is_empty() || native_koshei.is_some();
        let mut visits = if encounter.phase.is_none() && has_defenders {
            let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
                return UseDisposition::Rejected;
            };
            visits.live.retain(|visit| visit.active(runtime));
            if visits.live.len() + visits.returns.len()
                >= super::timed_encounter::MAX_TIMED_ENCOUNTERS
            {
                return UseDisposition::Exhausted;
            }
            let reserved = if room_return.is_some() {
                visits.returns.try_reserve_one()
            } else {
                visits.live.try_reserve(1)
            };
            if reserved.is_err() {
                return UseDisposition::Exhausted;
            }
            Some(visits)
        } else {
            None
        };
        let mut maior_attempt = if maior_room {
            let Ok(attempt) = states.maior_attempt.lock() else {
                return UseDisposition::Rejected;
            };
            Some(attempt)
        } else {
            None
        };
        let timira_room = callback.key == super::timira::FIGHT;
        let access_room = callback.key == thalassara_access::ENTRY;
        let mut timira_ending = if timira_room {
            let Ok(ending) = states.timira_ending.lock() else {
                return UseDisposition::Rejected;
            };
            if ending
                .as_ref()
                .is_some_and(|visit| visit.holds_room(runtime))
            {
                return UseDisposition::Occupied;
            }
            Some(ending)
        } else {
            None
        };
        let mut phosphorus_slot = if phosphorus_room {
            let Ok(slot) = states.phosphorus_trial.lock() else {
                return UseDisposition::Rejected;
            };
            if slot.is_some() {
                return UseDisposition::Occupied;
            }
            Some(slot)
        } else {
            None
        };
        let capture_required = prepared.is_some();
        let bind = |runtime: &mut ChannelRuntimeV1, actors: &[ExactActorRef]| {
            let actors = native_koshei.as_ref().map_or(actors, std::slice::from_ref);
            let roster = if capture_required {
                Some(oteryn_gameplay_entities::carrier::encounter_access::EncounterDefenders::from_admission(
                        party.iter().map(|(actor, _)| *actor).collect(), actors.to_vec(),
                    )?)
            } else {
                None
            };
            let moonsnow = (callback.key == moonsnow::ENTRY)
                .then(|| moonsnow::Attempt::new(runtime, actors, self.owner_now().get()))
                .transpose()?;
            let mimar = mimar_room
                .then(|| mimar::Attempt::arm(runtime, actors, self.owner_now().get()))
                .transpose()?;
            let maior = maior_room
                .then(|| {
                    super::maior::Attempt::arm(runtime, actors, &party, self.owner_now().get())
                })
                .transpose()?;
            let timira = timira_room
                .then(|| super::timira::Ending::arm(runtime, actors, &party))
                .transpose()?;
            let access = access_room
                .then(|| thalassara_access::Access::arm(runtime, actors, self.owner_now().get()))
                .transpose()?;
            let phosphorus = phosphorus_room
                .then(|| {
                    super::phosphorus::Trial::arm(
                        runtime,
                        map,
                        actors,
                        &party,
                        self.owner_now().get(),
                        phosphorus_difficulty,
                    )
                })
                .transpose()?;
            credits
                .map(|credits| {
                    super::super::encounter_phases::bind(
                        runtime,
                        encounter,
                        key,
                        actors,
                        &party,
                        credits,
                        self.movement_cells().clone(),
                        self.owner_now().get(),
                    )
                })
                .transpose()
                .map(|phase| PreparedPhase {
                    phase,
                    actors: actors.to_vec(),
                    roster,
                    moonsnow,
                    mimar,
                    maior,
                    timira,
                    access,
                    phosphorus,
                })
        };
        let paid = staged_source_boss.is_some();
        let result = if let Some(action) = staged_source_boss {
            let Ok(native) = runtime.stage_quest_encounter_with_phase(proofs, &monsters, bind)
            else {
                return UseDisposition::Rejected;
            };
            match action {
                PaidEncounter::Reserve(out) => {
                    let actors = native.prepared().actors.clone();
                    let Ok(slots) = native.reserve_spawns(
                        actor,
                        session,
                        actors,
                        party.iter().map(|(member, _)| *member).collect(),
                        local(encounter.room_min),
                        local(encounter.room_max),
                    ) else {
                        return UseDisposition::Rejected;
                    };
                    *out = Some(ReservedEncounter { slots, players });
                    return UseDisposition::Committed;
                }
                PaidEncounter::Hold(out) => {
                    let Ok(held) = native.reserve() else {
                        return UseDisposition::Rejected;
                    };
                    *out = Some(ReservedSourceBoss {
                        native: held,
                        players,
                    });
                    return UseDisposition::Committed;
                }
                PaidEncounter::Publish {
                    players: expected,
                    actors,
                    lever,
                } => {
                    if players != expected
                        || actors.is_some_and(|actors| native.prepared().actors != actors)
                    {
                        return UseDisposition::StaleState;
                    }
                    let Some(lever) = lever.take() else {
                        return UseDisposition::StaleState;
                    };
                    let (_, result) = native.publish();
                    lever.publish();
                    Ok(result)
                }
            }
        } else {
            runtime.commit_quest_encounter_with_phase(proofs, &monsters, bind, || {
                map.facts
                    .apply_quest_callback(key, expected_revision, after, &[], &[], false, None)
            })
        };
        let Ok((
            snapshots,
            PreparedPhase {
                phase,
                actors,
                roster,
                moonsnow,
                mimar,
                maior,
                timira,
                access,
                phosphorus,
            },
        )) = result
        else {
            return UseDisposition::Rejected;
        };
        if let Some((run, mut timed)) = group_transfer {
            timed.enqueue(run.reset_at(), run);
            states.owner_wake.notify_one();
        }
        if let (Some(capture), Some(prepared), Some(roster)) = (capture.as_mut(), prepared, roster)
        {
            capture.publish_encounter(prepared, roster);
        }
        if let (Some(phases), Some(phase)) = (&mut phases, phase) {
            phases.push(phase);
        }
        drop(phases);
        if let Some(attempt) = &mut maior_attempt {
            **attempt = maior;
        }
        drop(maior_attempt);
        if let Some(ending) = &mut timira_ending {
            **ending = timira;
        }
        drop(timira_ending);
        if let Some(slot) = &mut phosphorus_slot {
            **slot = phosphorus;
        }
        drop(phosphorus_slot);
        if access.is_some() {
            thalassara_access::project_portal(map, false);
        }
        if timira_lever {
            super::timira_bonus::start(
                &self.states.quest_callbacks.timira_bonus,
                runtime,
                map,
                &party,
                cause,
                self.owner_now().get(),
            );
        } else if let Some((room, _, _)) = shared_passage {
            super::timira_bonus::passage_started(
                &self.states.quest_callbacks.timira_bonus,
                runtime,
                room,
                (actor, session),
            );
        }
        if let Some(visits) = &mut visits {
            let visit = EncounterVisit {
                abandonment_scope: retire_abandoned_visit.then(|| runtime.encounter_owner_scope()),
                room: encounter.clone(),
                participants: party,
                creatures: actors.clone(),
                native_claim,
                moonsnow,
                mimar,
                timira_wave,
                access,
                phosphorus: phosphorus_room,
            };
            if let Some((deadline, timer)) = room_return {
                // A hunter can enter again before the old return fires.
                visits.returns.cancel_where(|pending| {
                    pending.visit.same_room(encounter) && pending.timer.scope == timer.scope
                });
                visits
                    .returns
                    .enqueue(deadline, ReturningVisit { visit, timer });
                states.owner_wake.notify_one();
            } else {
                visits.live.push(visit);
            }
        }
        drop(visits);
        // The ordinary spawn owner retains the ambient defender through both
        // personal quest cleanup and retirement of the player's room visit.
        if native_koshei.is_none()
            && let Some(reservation) = reservation
        {
            if paid {
                reservation.publish_staged(runtime, actors);
            } else if let Err(disposition) = reservation.publish(runtime, actors) {
                return disposition;
            }
        }
        self.project_encounter_movements(runtime, states, map, players, snapshots);
        UseDisposition::Committed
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
        self.tick_moonsnow(runtime, states, &mut visits, map);
        let now = self.owner_now().get();
        super::maior::tick(states, runtime, now);
        super::phosphorus::tick_owned(runtime, states, map, self.movement_cells(), now);
        let scope = runtime.encounter_owner_scope();
        visits.returns.expedite(now, |pending| {
            pending.timer.scope == scope
                && (pending.visit.timira_wave.is_some() || pending.visit.access.is_some())
                && !pending.visit.participants.iter().any(|(actor, _)| {
                    !states.is_dead(*actor)
                        && runtime
                            .read_actor_position(*actor)
                            .is_ok_and(|at| pending.visit.contains_position(at.position()))
                })
        });
        if let Some((boss, until)) = super::timira::tick(states, runtime, now) {
            visits.returns.expedite(until, |pending| {
                pending.timer.scope == scope && pending.visit.creatures.contains(&boss)
            });
        }
        for entry in visits
            .returns
            .iter_mut()
            .filter(|entry| entry.timer.scope == scope)
        {
            if entry.visit.abandonment_scope == Some(scope)
                && let Some(attempt) = &mut entry.visit.mimar
            {
                attempt.tick(runtime, now);
                attempt.refresh_miners(
                    runtime,
                    &mut entry.visit.creatures,
                    self.movement_cells(),
                    map,
                    now,
                );
                attempt.tick_souls(
                    runtime,
                    &mut entry.visit.creatures,
                    self.movement_cells(),
                    map,
                    now,
                );
            }
        }
        visits
            .live
            .retain_mut(|visit| visit.retain_after_departure(runtime, states));
        let doors = crate::map::floor::BundleDoors(&map.facts);
        visits.expire_returns(runtime, now, |runtime, player, exit| {
            let (actor, session, before) = player;
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
                runtime,
                self.movement_cells(),
                actor,
                session,
                before,
                exit,
                &doors,
            ) else {
                return false;
            };
            let Ok(after) = runtime.commit_source_step(proof) else {
                return false;
            };
            self.project_encounter_movements(runtime, states, map, vec![player], vec![after]);
            true
        });
        super::timira_bonus::sync(
            &self.states.quest_callbacks.timira_bonus,
            runtime,
            states,
            map,
            now,
        );
        for entry in visits
            .returns
            .iter_mut()
            .filter(|pending| pending.timer.scope == scope)
        {
            if let Some(access) = &mut entry.visit.access
                && access.tick(runtime, map, now)
            {
                for &(_, session) in &entry.visit.participants {
                    self.states
                        .chat
                        .push_quest_feedback(session, "The way to the inner sanctum is open.");
                }
            }
        }
        if !visits.returns.iter().any(|entry| {
            entry.timer.scope == scope
                && entry
                    .visit
                    .access
                    .as_ref()
                    .is_some_and(thalassara_access::Access::opened)
        }) {
            thalassara_access::project_portal(map, false);
        }
        for entry in visits
            .returns
            .iter_mut()
            .filter(|entry| entry.timer.scope == scope)
        {
            if let Some(wave) = &mut entry.visit.timira_wave {
                wave.tick(
                    runtime,
                    &entry.visit.room,
                    &mut entry.visit.creatures,
                    self.movement_cells(),
                    map,
                    now,
                );
            }
        }
    }

    pub(super) async fn retire_departed_visit(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        destination: MovementPositionSnapshot,
    ) {
        let (mut runtime, states) = self.lock_callback_guards().await;
        if runtime.bound_attacker_lease(actor, session).is_err()
            || runtime.read_actor_position(actor) != Ok(destination)
        {
            return;
        }
        if let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() {
            visits.live.retain_mut(|visit| {
                if visit.participants.contains(&(actor, session))
                    && visit.contains_position(origin.position())
                    && !visit.contains_position(destination.position())
                {
                    return visit.retain_after_departure(&mut runtime, &states);
                }
                true
            });
        }
    }

    fn project_encounter_movements(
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "encounter_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "elemental_tests.rs"]
mod elemental_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod departure_tests {
    use super::*;

    #[test]
    fn cradle_departure_retires_defender_after_ownership_generation_change() -> Result<(), String> {
        let (previous, _, _) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(71);
        let binding = previous.binding();
        let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
            binding.runtime_scope(),
            binding.node_id(),
            binding.node_registration_revision(),
            2,
            2,
            "runtime-scope-assignment:2",
            2,
            previous.content_pin().clone(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let room = world_callbacks::embedded_callbacks()?
            .iter()
            .find(|callback| callback.key == CRADLE_BATTLE_LEVER)
            .and_then(|callback| callback.effects.encounter.clone())
            .ok_or("Cradle battle encounter")?;
        let boss = room.monsters.first().ok_or("Cradle defender")?;
        // Model a visit retaining a live defender at successor reconciliation.
        let defender = runtime
            .admit_encounter_actor(&boss.creature, 20, local(boss.position))
            .map_err(|e| format!("{e:?}"))?;
        let mut visit = EncounterVisit {
            abandonment_scope: Some(previous.encounter_owner_scope()),
            room,
            participants: Vec::new(),
            creatures: vec![defender],
            native_claim: None,
            moonsnow: None,
            mimar: None,
            timira_wave: None,
            access: None,
            phosphorus: false,
        };

        assert!(runtime.contains_live_creature(defender));
        assert!(!visit.retain_after_departure(&mut runtime, &ChannelSpellStates::default()));
        assert!(!runtime.contains_live_creature(defender));
        assert!(visit.creatures.is_empty());
        Ok(())
    }
}
