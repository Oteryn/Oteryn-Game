//! Timed waves and terminal credit owned by the existing channel encounter registry.

use crate::foundation::{CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::Participant;
use oteryn_gameplay_quests::quest::source_deaths;
use oteryn_gameplay_quests::quest::world_callbacks::EncounterSequence;

pub fn admit(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    party: &[(ExactActorRef, GameSessionId)],
    sequence: &EncounterSequence,
) -> Result<Vec<Participant>, CarrierError> {
    let rule = source_deaths::rule(&sequence.death_transition).ok_or(CarrierError::PlanConflict)?;
    let catalogue = owner
        .quest_catalogue
        .as_ref()
        .ok_or(CarrierError::PlanConflict)?;
    if catalogue.transition(&rule.transition).is_none() {
        return Err(CarrierError::PlanConflict);
    }
    let sessions = owner
        .states
        .quest_sessions
        .lock()
        .map_err(|_| CarrierError::PlanConflict)?;
    party
        .iter()
        .map(|&(actor, session)| {
            let lease = runtime.bound_attacker_lease(actor, session)?;
            let copy = sessions
                .get(&session)
                .and_then(|entry| entry.copy.as_ref())
                .ok_or(CarrierError::PlanConflict)?;
            if !rule.active(copy.tracks()) {
                return Err(CarrierError::PlanConflict);
            }
            Ok(Participant {
                actor,
                session,
                character: *lease.character_id().as_bytes(),
                lease_generation: lease.generation(),
                observed_revision: copy
                    .character_revision()
                    .ok_or(CarrierError::PlanConflict)?
                    .get(),
            })
        })
        .collect()
}
