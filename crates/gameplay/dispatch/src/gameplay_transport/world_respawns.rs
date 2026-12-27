//! Wake/mutex composition for the World-owned, session-independent respawn job.
use super::ComposedFreshAdmission;
#[cfg(test)]
use crate::foundation::owner_timer::SemanticTimeMicros;
#[cfg(test)]
use crate::monster_owner_cycle::respawn_job::MonsterRespawnJob;
use crate::monster_owner_cycle::respawn_job::RespawnExit;
use oteryn_foundation::CancellationToken;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::{
    log_scope, stopping_first,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::world_respawns::{
    MonotonicRespawnWake, RespawnWake, UNCHANGED_BOSS_RECHECK, drive, unchanged_boss_recheck,
};

#[path = "world_respawns/elemental.rs"]
pub(super) mod elemental;
#[cfg(test)]
#[path = "world_respawns/night_cycle.rs"]
pub(super) mod night_cycle;
#[path = "world_respawns/raven_herb.rs"]
pub(super) mod raven_herb;
pub(super) mod secret_chamber_blooms;
pub(super) mod timira_water;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn run_world_respawns(
        &self,
        shutdown: &CancellationToken,
    ) -> (&'static str, RespawnExit) {
        self.quests().run_world_respawns(shutdown).await
    }

    pub(super) async fn boss_spawn_pass(
        &self,
        timers: &mut std::collections::BTreeMap<String, Option<tokio::time::Instant>>,
    ) -> Result<bool, RespawnExit> {
        self.quests().boss_spawn_pass(timers).await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod world_respawns_tests;
