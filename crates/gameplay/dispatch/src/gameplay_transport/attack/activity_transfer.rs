//! Retain the existing actor-owned attack state across a physical activity move.
//! Extraction precedes the native freeze, so ordinary pruning cannot discard a
//! frozen source actor's live deadlines while its durable outcome is uncertain.
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ActivityTransferMember, CharacterLease};

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::activity_transfer::PreparedActivityAttackStates;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "activity_transfer_tests.rs"]
mod tests;
