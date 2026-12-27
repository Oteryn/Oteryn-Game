//! Native room admissions share the existing death capture owner and its lock order.
#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_entities::carrier::encounter_access::EncounterDefenders;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::encounters::{KosheiVisitClaim, PreparedEncounter};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::encounters::EncounterRun;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::encounters::Participant;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::encounters::capture;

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
