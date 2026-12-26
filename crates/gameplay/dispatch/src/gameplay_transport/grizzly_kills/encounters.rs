//! Native room admissions share the existing death capture owner and its lock order.
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_entities::carrier::encounter_access::EncounterDefenders;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::encounters::{KosheiVisitClaim, PreparedEncounter};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::encounters::EncounterRun;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::encounters::Participant;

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
