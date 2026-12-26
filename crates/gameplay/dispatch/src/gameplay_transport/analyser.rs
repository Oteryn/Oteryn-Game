//! ANALYSER-EMIT-1: bounded advisory facts, derived only from committed outcomes.
//! Rules never read these facts. Only selected, exact actor/session bindings have queues.
use std::collections::HashMap;
#[cfg(test)]
#[allow(unused_imports)]
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::analyser::AnalyserItemCount;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::analyser::{AnalyserFact, AnalyserImpact};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::damage_element::DamageElement;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::AnalyserStreams;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::HitSource;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::{
    CharmImpact, DeathReceipts, element, race, source,
};

#[path = "analyser/production.rs"]
mod production;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "analyser/tests.rs"]
mod tests;
