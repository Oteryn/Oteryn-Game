//! Source waves and physical rewards below #2769's ActivityHandoffOwner. This adapter
//! receives an already allocated, accepted Instance; it cannot create a scope or session.
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::runtime::SOULPIT_TEST_COLLIDE_WAVE_SPAWNS;
pub use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::runtime::{
    ActivityFuture, ActivityHandoffOwnerRuntime, ActivityHandoffScene, SoulpitActivityBinding,
    SoulpitBossReward, SoulpitKernel, SoulpitRuntimeError, drive_soulpit_activity,
    drive_soulpit_deadlines, interrupt_soulpit_activity, next_soulpit_deadline,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "runtime/tests.rs"]
mod tests;
