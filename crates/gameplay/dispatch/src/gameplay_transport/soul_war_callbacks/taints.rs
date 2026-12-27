//! Current Quest DATA for the source callbacks; no independent HP or taint state.
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Room;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use crate::foundation::{ChannelRuntimeV1, GameSessionId, MovementLocalPosition};
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::{
    CurrentTaints, Geometry, binding,
};

#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::soul_war_callbacks::taints::source_player_census;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::soul_war_callbacks::taints::{refresh, taint_readers};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::third_policy;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "taints_retained_tests.rs"]
mod retained_tests;
