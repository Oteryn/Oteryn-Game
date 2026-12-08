//! Native room admissions share the existing death capture owner and its lock order.
use super::*;
use crate::foundation::CharacterLease;
use oteryn_gameplay_entities::carrier::encounter_access::EncounterDefenders;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_RUNS: usize = 64;

/// The room visit and its kill capture share the same claim on a live ambient defender.
/// Both owners read or retire it in a turn of the same Channel runtime.
#[derive(Debug)]
pub(in crate::gameplay_transport) struct KosheiVisitClaim {
    actor: ExactActorRef,
    session: GameSessionId,
    lease: CharacterLease,
    retired: AtomicBool,
}

impl KosheiVisitClaim {
    pub(in crate::gameplay_transport) fn new(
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

    pub(in crate::gameplay_transport) fn holds(&self, runtime: &ChannelRuntimeV1) -> bool {
        !self.retired() && runtime.player_slot_matches_lease(self.actor, self.session, self.lease)
    }

    pub(in crate::gameplay_transport) fn retire(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        if self.actor == actor && self.session == session && self.holds(runtime) {
            self.retired.store(true, Ordering::Relaxed);
        }
    }
}

#[derive(Debug)]
pub(super) struct Participant {
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    pub(super) character: [u8; 16],
    pub(super) lease_generation: u64,
    pub(super) admission_revision: Option<u64>,
}
#[derive(Debug)]
pub(super) struct EncounterRun {
    pub(super) source: String,
    pub(super) definition_hash: [u8; 32],
    pub(super) participants: Vec<Participant>,
    pub(super) roster: EncounterDefenders,
    native_claim: Option<Arc<KosheiVisitClaim>>,
}

pub(in crate::gameplay_transport) struct PreparedEncounter {
    source: String,
    definition_hash: [u8; 32],
    participants: Vec<Participant>,
    native_claim: Option<Arc<KosheiVisitClaim>>,
}
impl GrizzlyCaptureCache {
    /// Every allocation, lease and active source check precedes physical publication.
    pub(in crate::gameplay_transport) fn prepare_encounter(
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
    pub(in crate::gameplay_transport) fn publish_encounter(
        &mut self,
        prepared: PreparedEncounter,
        roster: EncounterDefenders,
    ) {
        self.encounters.push(EncounterRun {
            source: prepared.source,
            definition_hash: prepared.definition_hash,
            participants: prepared.participants,
            roster,
            native_claim: prepared.native_claim,
        });
    }

    /// Another enrolled player can cross the shared passage after its boss has spawned.
    pub(in crate::gameplay_transport) fn note_shared_room_arrival(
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
    pub(in crate::gameplay_transport) fn encounter_door_allowed(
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

/// Freeze only the exact native source run; social-party membership cannot add recipients.
pub(super) fn capture(
    runtime: &ChannelRuntimeV1,
    entry: &PendingKillSettlement,
    snapshots: &[TaskSnapshot],
    runs: &[EncounterRun],
    principal_present: bool,
) -> Vec<crate::gameplay_transport::quest_kills::Recipient> {
    use crate::durability::quest_state::{
        encounter_deaths::EncounterDeathContext,
        native_kills::{NativeDeathSource, NativeQuestDeath},
    };
    if !principal_present {
        return Vec::new();
    }
    let principal = entry.facts.principal;
    let (scope, generation) = runtime.encounter_owner_scope();
    let mut recipients = Vec::new();
    for run in runs {
        if !run.roster.defenders().contains(&entry.target)
            || run
                .native_claim
                .as_ref()
                .is_some_and(|claim| !claim.holds(runtime))
            || !run.participants.iter().any(|participant| {
                participant.admission_revision.is_some()
                    && participant.actor == principal.actor
                    && participant.session == principal.session
                    && participant.character == *principal.character.as_bytes()
                    && participant.lease_generation == principal.lease_generation
            })
        {
            continue;
        }
        for participant in &run.participants {
            let Some(admission_revision) = participant.admission_revision else {
                continue;
            };
            let Some(snapshot) = snapshots.iter().find(|snapshot| {
                snapshot.actor == participant.actor
                    && snapshot.session == participant.session
                    && snapshot.character == participant.character
                    && snapshot.lease_generation == participant.lease_generation
                    && snapshot.observed_revision >= admission_revision
            }) else {
                continue;
            };
            for counter in &snapshot.native_counters {
                if !counter.creditable
                    || counter.creature != entry.creature
                    || counter.encounter_source.as_deref() != Some(run.source.as_str())
                    || counter.definition_hash != Some(run.definition_hash)
                {
                    continue;
                }
                recipients.push(crate::gameplay_transport::quest_kills::Recipient {
                    actor: participant.actor,
                    session: participant.session,
                    character: participant.character,
                    lease_generation: participant.lease_generation,
                    death: NativeQuestDeath {
                        transition: counter.transition.clone(),
                        creature: entry.creature.clone(),
                        observed_revision: admission_revision,
                        definition_hash: Some(run.definition_hash),
                        source: NativeDeathSource::Encounter(EncounterDeathContext {
                            source: run.source.clone(),
                            scope,
                            scope_generation: generation.get(),
                            character: participant.character,
                            session: participant.session,
                            lease_generation: participant.lease_generation,
                            participant: participant.actor.placement_identity(),
                            defender: entry.target.corpse_identity(),
                        }),
                    },
                });
            }
        }
    }
    recipients
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, CombatDeathFixture, ScopeOwnershipGeneration, WorldId};

    #[test]
    fn engenc_room_door_requires_its_exact_committed_defenders() -> Result<(), String> {
        fn checked(error: impl std::fmt::Debug) -> String {
            format!("{error:?}")
        }
        let id = |seed| {
            [
                seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
            ]
        };
        let mut fixture = CombatDeathFixture::new(
            WorldId::decode(&id(1)).map_err(checked)?,
            ChannelId::decode(&id(2)).map_err(checked)?,
            ScopeOwnershipGeneration::new(1).map_err(checked)?,
        )
        .map_err(checked)?;
        let target = fixture.actor();
        let mut participant = target;
        participant.0.actor_local_id.0 += 1;
        let session = GameSessionId::decode(&id(3)).map_err(checked)?;
        let hash = [4; 32];
        let mut cache = GrizzlyCaptureCache::default();
        cache.encounters.push(EncounterRun {
            source: "source-room".into(),
            definition_hash: hash,
            participants: vec![Participant {
                actor: participant,
                session,
                character: id(5),
                lease_generation: 2,
                admission_revision: Some(10),
            }],
            roster: EncounterDefenders::new(&[participant], &[target]).map_err(checked)?,
            native_claim: None,
        });
        assert!(!cache.encounter_door_allowed("source-room", hash, participant, session, 2));
        assert!(cache.encounter_door_allowed("other-room", hash, participant, session, 2));
        fixture
            .strike("engenc-room-defender", CombatDeathFixture::HEALTH)
            .map_err(checked)?;
        let (death, _) = fixture.project_death().map_err(checked)?;
        assert_eq!(cache.encounters[0].roster.record_death(death), Some(0));
        assert!(cache.encounter_door_allowed("source-room", hash, participant, session, 2));
        assert!(!cache.encounter_door_allowed("source-room", [6; 32], participant, session, 2));
        assert!(!cache.encounter_door_allowed("source-room", hash, participant, session, 3));
        assert_eq!(cache.encounters[0].roster.record_death(death), None);
        // Any unfinished replay/admission vetoes; an old completed run cannot bless it.
        cache.encounters.push(EncounterRun {
            source: "source-room".into(),
            definition_hash: hash,
            participants: vec![Participant {
                actor: participant,
                session,
                character: id(5),
                lease_generation: 2,
                admission_revision: Some(11),
            }],
            roster: EncounterDefenders::new(&[participant], &[target]).map_err(checked)?,
            native_claim: None,
        });
        assert!(!cache.encounter_door_allowed("source-room", hash, participant, session, 2));
        Ok(())
    }
}
