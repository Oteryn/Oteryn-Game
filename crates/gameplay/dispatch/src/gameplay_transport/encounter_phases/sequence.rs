//! Timed waves and terminal credit owned by the existing channel encounter registry.
use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::EncounterSequence;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::{SettleStep, settle_step};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::Participant;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::local;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::Fight;

#[cfg(test)]
pub(in crate::gameplay_transport) fn admit(
    owner: &super::super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    party: &[(ExactActorRef, GameSessionId)],
    sequence: &EncounterSequence,
) -> Result<Vec<Participant>, CarrierError> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::sequence::admit(
        &owner.quests(),
        runtime,
        party,
        sequence,
    )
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
