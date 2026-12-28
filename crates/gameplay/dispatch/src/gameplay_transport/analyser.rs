//! ANALYSER-EMIT-1: bounded advisory facts, derived only from committed outcomes.
//! Rules never read these facts. Only selected, exact actor/session bindings have queues.
#[cfg(test)]
#[allow(unused_imports)]
use std::num::NonZeroU32;

#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::GameSessionId;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::analyser::{AnalyserFact, AnalyserImpact};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::damage_element::DamageElement;

#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::AnalyserStreams;
#[cfg(test)]
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::DeathReceipts;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::HitSource;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::element;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::race;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::source;

#[path = "analyser/production.rs"]
mod production;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "analyser/tests.rs"]
mod tests;
