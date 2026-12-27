//! PAR-M10: underwater ground drowns a character who steps onto it.
//!
//! Crystal `data/scripts/movements/drowning.lua` at
//! `201189f871d23597b82caf88fd611454a2ddefb8` (Canary
//! `47dfd51f45280a59a1d3e50ba7edd573d7234446` holds the same script) registers StepIn and
//! StepOut on twelve ground ids. StepIn adds a drown condition unless the head slot holds a
//! diving helmet; StepOut removes drown and haste. The damage and the interval follow Global, not
//! Crystal: TibiaWiki `Helmet_of_the_Deep` revision 1148766 states "5 times 20 Drowning
//! damage kicking in after four seconds", and `Drowning` revision 854368 states 20 damage
//! every 4 seconds. The helmet protection is the equipment `SUPPRESS_DROWN` suppression,
//! which the condition store answers with `Immune`.
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
#[cfg(test)]
#[allow(unused_imports)]
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_domain::domain::condition::{
    ConditionType, ConditionValues, ConflictKey, DotElement,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::is_environment_drown;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::{DROWN_DEFINITION_KEY, DROWN_SOURCE, UNDERWATER_GROUND_IDS, drown_definition};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "underwater_drown_tests.rs"]
mod tests;

#[test]
fn loads_drowning() {
    assert!(drown_definition().is_some());
}
