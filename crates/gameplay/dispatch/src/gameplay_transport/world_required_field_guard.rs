//! ADMIT0 §6: immutable requirements are useful only for the independently current owner.
#[cfg(test)]
use super::world_required_capabilities::BoundRequiredCapabilities;
#[cfg(test)]
use crate::foundation::RuntimeScopeRefV1;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::world_required_field_guard::player_origin;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::world_required_field_guard::{
    FieldCapabilityRefusal, check,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "world_required_field_guard_tests.rs"]
mod tests;
