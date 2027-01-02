//! Retain the existing actor-owned attack state across a physical activity move.
//! Extraction precedes the native freeze, so ordinary pruning cannot discard a
//! frozen source actor's live deadlines while its durable outcome is uncertain.
#[cfg(test)]
use crate::combat_attack::{AttackConstants, TargetFacts};
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ActivityTransferMember, CharacterLease};
#[cfg(test)]
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
#[cfg(test)]
use oteryn_protocol_oteryn::attack::{ChaseMode, FightMode as WireFightMode, FightModes};
#[cfg(test)]
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
#[cfg(test)]
use oteryn_simulation_determinism::SemanticTimeMicros;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use tokio::time::{Duration, Instant};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::attack::activity_transfer::PreparedActivityAttackStates;

#[cfg(test)]
mod tests;
