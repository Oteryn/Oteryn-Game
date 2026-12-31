//! Core part of `gameplay_transport::quest_callbacks::encounter`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod cannon_window;
pub mod escape_sources;
pub mod mimar;
pub mod mimar_souls;
pub mod moonsnow;
pub mod thalassara_access;
pub mod timira_waves;
mod visit_spawn;

use super::super::grizzly_kills::KosheiVisitClaim;
use super::scheduler::QuestScheduler;
use super::*;
use crate::content::CollisionClass;
use crate::content::LogicalCell;
use oteryn_gameplay_entities::carrier::encounter_access::ReservedQuestEncounter;
use oteryn_gameplay_quests::quest::world_callbacks::ClearedEncounterWave;
use std::sync::Arc;

pub fn room_contains(
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    at: MovementLocalPosition,
) -> bool {
    encounter
        .areas()
        .any(|[min, max]| bounds_contain(min, max, at))
}

pub fn bounds_contain(
    min: oteryn_gameplay_quests::quest::world_callbacks::Position,
    max: oteryn_gameplay_quests::quest::world_callbacks::Position,
    at: MovementLocalPosition,
) -> bool {
    at.floor == -i16::from(min.floor)
        && (i32::from(min.x)..=i32::from(max.x)).contains(&at.x)
        && (i32::from(min.y)..=i32::from(max.y)).contains(&at.y)
}

pub type EncounterPlayer = (ExactActorRef, GameSessionId, MovementPositionSnapshot);

pub type EncounterCensus = [(
    ExactActorRef,
    MovementPositionSnapshot,
    Option<GameSessionId>,
)];

pub struct ReservedSourceBoss {
    pub native: ReservedQuestEncounter,
    pub players: Vec<EncounterPlayer>,
}

pub type EncounterScope = (
    crate::foundation::RuntimeScopeRefV1,
    crate::foundation::ScopeOwnershipGeneration,
);

pub struct RoomReturn {
    pub exit: MovementLocalPosition,
    pub entrant: (ExactActorRef, GameSessionId),
    pub party: Vec<(ExactActorRef, GameSessionId, u64)>,
    pub lease_generation: u64,
    pub scope: EncounterScope,
}

pub struct EncounterVisit {
    pub abandonment_scope: Option<EncounterScope>,
    pub room: oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    pub participants: Vec<(ExactActorRef, GameSessionId)>,
    pub creatures: Vec<ExactActorRef>,
    pub native_claim: Option<Arc<KosheiVisitClaim>>,
    pub moonsnow: Option<moonsnow::Attempt>,
    pub mimar: Option<mimar::Attempt>,
    pub timira_wave: Option<timira_waves::Wave>,
    pub access: Option<thalassara_access::Access>,
    pub phosphorus: bool,
    pub lease: Option<RoomLease>,
    pub recovery: Option<VisitRecovery>,
    pub follow_up: Option<ClearedEncounterWave>,
    pub defeated: Vec<ExactActorRef>,
}

#[derive(Clone, Copy)]
pub struct RoomLease {
    pub source: u64,
    pub deadline: u64,
    pub scope: EncounterScope,
    pub content: [u8; 32],
}

impl EncounterVisit {
    pub fn follow_up_due(&self) -> bool {
        self.follow_up.is_some()
            && !self.creatures.is_empty()
            && self.defeated.len() == self.creatures.len()
    }
}

pub struct VisitRecovery {
    pub source: String,
    pub quest: String,
    pub due_us: u64,
    pub defeated: bool,
    pub return_to: MovementLocalPosition,
}

/// How soon a visit that waits for an open cannon load looks again.
pub const OPEN_LOAD_US: u64 = 250_000;

pub struct ReturningVisit {
    pub visit: EncounterVisit,
    pub timer: RoomReturn,
}

#[derive(Default)]
pub struct EncounterVisits {
    native: Option<visit_spawn::NativeVisit>,
    pub live: Vec<EncounterVisit>,
    pub returns: QuestScheduler<ReturningVisit>,
    reinforcement_portals: bool,
}

impl EncounterVisits {
    pub fn iter(&self) -> impl Iterator<Item = &EncounterVisit> {
        self.live
            .iter()
            .chain(self.returns.iter().map(|pending| &pending.visit))
    }

    pub fn next_due_us(&self) -> Option<u64> {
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

    pub(super) fn next_recovery_due_us(&self) -> Option<u64> {
        self.live
            .iter()
            .filter_map(|visit| visit.recovery.as_ref())
            .filter(|recovery| !recovery.defeated)
            .map(|recovery| recovery.due_us)
            .min()
    }

    pub fn expire_returns(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        owes_load: impl Fn(ExactActorRef) -> bool,
        mut eject: impl FnMut(&mut ChannelRuntimeV1, EncounterPlayer, MovementLocalPosition) -> bool,
    ) {
        let scope = runtime.encounter_owner_scope();
        self.returns.run_due(
            now,
            |pending| pending.timer.scope.0 != scope.0 || pending.timer.scope == scope,
            |deadline, pending| {
                // A taken Crystal still has to load its cannon, so the visit waits for it.
                if pending.timer.scope == scope
                    && let Some(attempt) = &mut pending.visit.mimar
                    && attempt.waits_for_loads(&owes_load)
                {
                    return Some(now.saturating_add(OPEN_LOAD_US));
                }
                (pending.timer.scope != scope || pending.expire(runtime, &mut eject))
                    .then_some(deadline)
            },
        );
    }
}

impl EncounterVisit {
    /// A group lease holds its room until the deadline, even after its defenders die.
    pub fn active_at(&self, runtime: &ChannelRuntimeV1, now: u64) -> bool {
        if let Some(lease) = self.lease {
            return now < lease.deadline
                && lease.scope == runtime.encounter_owner_scope()
                && lease.content == runtime.content_pin().server_artifact_digest();
        }
        self.active(runtime)
    }

    pub fn active(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.native_claim
            .as_ref()
            .is_none_or(|claim| claim.holds(runtime))
            && self
                .creatures
                .iter()
                .any(|actor| runtime.contains_live_creature(*actor))
    }

    pub fn contains_position(&self, at: MovementLocalPosition) -> bool {
        room_contains(&self.room, at)
            || (self.mimar.is_some() && mimar::upper_floor(at))
            || (self.phosphorus && super::phosphorus::admits_arena(at))
            || self
                .moonsnow
                .as_ref()
                .is_some_and(|attempt| attempt.contains_escape_corridor(at))
    }

    pub fn same_room(&self, encounter: &world_callbacks::Encounter) -> bool {
        self.room.room_min == encounter.room_min && self.room.room_max == encounter.room_max
    }

    fn remove_live_defenders(&mut self, runtime: &mut ChannelRuntimeV1) {
        self.creatures.retain(|actor| {
            runtime.contains_live_creature(*actor)
                && runtime.remove_encounter_actor(*actor).is_err()
        });
    }

    pub fn retain_after_departure(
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
    pub fn permits_thalassara_gate(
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

    pub fn boss_room_occupied(
        &self,
        runtime: &ChannelRuntimeV1,
        encounter: &world_callbacks::Encounter,
        census: &EncounterCensus,
        entrant: (ExactActorRef, GameSessionId, Option<MovementLocalPosition>),
    ) -> bool {
        let (actor, session, personal_entry) = entrant;
        census.iter().any(|(who, pos, occupant_session)| {
            occupant_session.is_some()
                && match encounter.spectator_bounds {
                    Some([min, max]) => bounds_contain(min, max, pos.position()),
                    None => room_contains(encounter, pos.position()),
                }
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
    pub fn retire_respawned_koshei_visit(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.retire_koshei_visit(runtime, actor, session, None);
    }

    pub fn retire_koshei_visit(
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
