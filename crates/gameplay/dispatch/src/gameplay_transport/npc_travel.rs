//! The travel hold of `oteryn-gameplay-dispatch-npc`.
pub(super) use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_travel::*;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use crate::durability::npc_travel::{ConsumeReplay, PendingArrival, TravelOccurrence};
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use crate::foundation::{CommandRef, RuntimeScopeRefV1, ScopeRuntimeFence};
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use std::time::{Duration, Instant};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "npc_travel_tests.rs"]
mod tests;
