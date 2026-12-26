//! Core part of `gameplay_transport::grizzly_kills::encounters`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::foundation::CharacterLease;
use oteryn_gameplay_entities::carrier::encounter_access::EncounterDefenders;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

const MAX_RUNS: usize = 64;

/// The room visit and its kill capture share the same claim on a live ambient defender.
/// Both owners read or retire it in a turn of the same Channel runtime.
#[derive(Debug)]
pub struct KosheiVisitClaim {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    lease: CharacterLease,
    retired: AtomicBool,
}

impl KosheiVisitClaim {
    pub fn new(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Self> {
        Some(Self {
            actor,
            session,
            lease: runtime.bound_attacker_lease(actor, session).ok()?,
            retired: AtomicBool::new(false),
        })
    }

    fn retired(&self) -> bool {
        self.retired.load(Ordering::Relaxed)
    }

    pub fn holds(&self, runtime: &ChannelRuntimeV1) -> bool {
        !self.retired() && runtime.player_slot_matches_lease(self.actor, self.session, self.lease)
    }

    pub fn retire(&self, runtime: &ChannelRuntimeV1, actor: ExactActorRef, session: GameSessionId) {
        if self.actor == actor && self.session == session && self.holds(runtime) {
            self.retired.store(true, Ordering::Relaxed);
        }
    }
}

#[derive(Debug)]
pub struct Participant {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease_generation: u64,
    pub admission_revision: Option<u64>,
}

#[derive(Debug)]
pub struct EncounterRun {
    pub source: String,
    pub definition_hash: [u8; 32],
    pub participants: Vec<Participant>,
    pub roster: EncounterDefenders,
    pub native_claim: Option<Arc<KosheiVisitClaim>>,
}

pub struct PreparedEncounter {
    pub source: String,
    pub definition_hash: [u8; 32],
    pub participants: Vec<Participant>,
    pub native_claim: Option<Arc<KosheiVisitClaim>>,
}

impl GrizzlyCaptureCache {
    /// Every allocation, lease and active source check precedes physical publication.
    pub fn prepare_encounter(
        &mut self,
        runtime: &ChannelRuntimeV1,
        source: &str,
        definition_hash: [u8; 32],
        selected: &[(ExactActorRef, GameSessionId)],
        native_claim: Option<Arc<KosheiVisitClaim>>,
        first_in_shared_room: Option<(ExactActorRef, GameSessionId)>,
    ) -> Result<PreparedEncounter, ()> {
        if native_claim.as_ref().is_some_and(|claim| {
            selected != [(claim.actor, claim.session)].as_slice() || !claim.holds(runtime)
        }) {
            return Err(());
        }
        self.encounters.retain(|run| {
            let current = match &run.native_claim {
                Some(claim) => claim.holds(runtime),
                None => run.participants.iter().any(|participant| {
                    runtime
                        .bound_attacker_lease(participant.actor, participant.session)
                        .is_ok_and(|lease| {
                            lease.character_id().as_bytes() == &participant.character
                                && lease.generation() == participant.lease_generation
                        })
                }),
            };
            current
                && run.roster.defenders().iter().any(|actor| {
                    runtime.contains_live_creature(*actor)
                        || runtime.retains_corpse_projection(*actor)
                })
        });
        if self.encounters.len() >= MAX_RUNS
            || !(1..=8).contains(&selected.len())
            || self.encounters.iter().any(|run| {
                run.source == source
                    && run
                        .roster
                        .defenders()
                        .iter()
                        .any(|actor| runtime.contains_live_creature(*actor))
            })
        {
            return Err(());
        }
        self.encounters.try_reserve(1).map_err(|_| ())?;
        let mut participants = Vec::new();
        participants.try_reserve(selected.len()).map_err(|_| ())?;
        for &(actor, session) in selected {
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .map_err(|_| ())?;
            let admission_revision =
                if first_in_shared_room.is_some_and(|first| first != (actor, session)) {
                    None
                } else {
                    let snapshot = self
                        .sessions
                        .iter()
                        .find(|snapshot| {
                            snapshot.actor == actor
                                && snapshot.session == session
                                && snapshot.character == *lease.character_id().as_bytes()
                                && snapshot.lease_generation == lease.generation()
                                && snapshot.observed_revision > 0
                                && snapshot.native_counters.iter().any(|counter| {
                                    counter.encounter_source.as_deref() == Some(source)
                                        && counter.definition_hash == Some(definition_hash)
                                })
                        })
                        .ok_or(())?;
                    Some(snapshot.observed_revision)
                };
            participants.push(Participant {
                actor,
                session,
                character: *lease.character_id().as_bytes(),
                lease_generation: lease.generation(),
                admission_revision,
            });
        }
        Ok(PreparedEncounter {
            source: source.into(),
            definition_hash,
            participants,
            native_claim,
        })
    }
    /// Capacity was reserved by prepare_encounter under this same cache guard.
    pub fn publish_encounter(&mut self, prepared: PreparedEncounter, roster: EncounterDefenders) {
        self.encounters.push(EncounterRun {
            source: prepared.source,
            definition_hash: prepared.definition_hash,
            participants: prepared.participants,
            roster,
            native_claim: prepared.native_claim,
        });
    }

    /// Another enrolled player can cross the shared passage after its boss has spawned.
    pub fn note_shared_room_arrival(
        &mut self,
        runtime: &ChannelRuntimeV1,
        source: &str,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
            return;
        };
        let Some(snapshot) = self.sessions.iter().find(|snapshot| {
            snapshot.actor == actor
                && snapshot.session == session
                && snapshot.character == *lease.character_id().as_bytes()
                && snapshot.lease_generation == lease.generation()
                && snapshot.observed_revision > 0
        }) else {
            return;
        };
        let Some(run) = self.encounters.iter_mut().find(|run| {
            run.source == source
                && run
                    .roster
                    .defenders()
                    .iter()
                    .any(|defender| runtime.contains_live_creature(*defender))
                && snapshot.native_counters.iter().any(|counter| {
                    counter.encounter_source.as_deref() == Some(source)
                        && counter.definition_hash == Some(run.definition_hash)
                })
        }) else {
            return;
        };
        if let Some(participant) = run.participants.iter_mut().find(|participant| {
            participant.actor == actor
                && participant.session == session
                && participant.character == snapshot.character
                && participant.lease_generation == snapshot.lease_generation
                && participant.admission_revision.is_none()
        }) {
            participant.admission_revision = Some(snapshot.observed_revision);
        }
    }
}

impl GrizzlyCaptureCache {
    /// A retained unfinished admission vetoes its door even if an earlier run left durable credit.
    /// An absent admission lets the durable goal owner handle reconnect recovery.
    pub fn encounter_door_allowed(
        &self,
        source: &str,
        hash: [u8; 32],
        actor: ExactActorRef,
        session: GameSessionId,
        lease_generation: u64,
    ) -> bool {
        self.encounters
            .iter()
            .filter(|run| {
                run.source == source
                    && run
                        .native_claim
                        .as_ref()
                        .is_none_or(|claim| !claim.retired())
            })
            .all(|run| {
                let Some(participant) = run.participants.iter().find(|participant| {
                    participant.actor == actor && participant.session == session
                }) else {
                    return true;
                };
                run.definition_hash == hash
                    && participant.admission_revision.is_some()
                    && participant.lease_generation == lease_generation
                    && run.roster.complete_for(actor)
            })
    }
}
