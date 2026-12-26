//! Timed waves and terminal credit owned by the existing channel encounter registry.
use super::*;
use oteryn_gameplay_quests::quest::{source_deaths, world_callbacks::EncounterSequence};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::{SettleStep, settle_step};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::Participant;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::local;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::Fight;

pub(in crate::gameplay_transport) fn admit(
    owner: &super::super::ComposedFreshAdmission<'_, '_, '_>,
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

#[cfg(test)]
mod tests {
    use super::{SettleStep, settle_step};

    #[test]
    fn discarded_terminal_settle_frees_the_arena_at_the_deadline() {
        // The last wave's kill is captured but its entry is discarded unsettled.
        assert_eq!(settle_step(Some(false), 10, 20), SettleStep::Hold);
        assert_eq!(settle_step(Some(false), 20, 20), SettleStep::Timeout);
        assert_eq!(settle_step(Some(true), 30, 20), SettleStep::Victory);
        assert_eq!(settle_step(None, 10, 20), SettleStep::Waves);
        assert_eq!(settle_step(None, 20, 20), SettleStep::Timeout);
    }
}
