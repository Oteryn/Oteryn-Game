//! Core part of `gameplay_transport::soulpit::cadence`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::world_respawns::log_respawn_owner_exit;
use crate::gameplay_transport::AdmissionOwners;
use crate::monster_owner_cycle::respawn_job::RespawnExit;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn retire_soulpit_owner(&self, cause: &str) -> RespawnExit {
        let mut runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        runtime.retire_owner_cycle();
        drop(runtime);
        log_respawn_owner_exit(
            "soulpits",
            RespawnExit::StaleOwner,
            binding.runtime_scope(),
            Some(binding),
            None,
            Some(cause),
        );
        RespawnExit::StaleOwner
    }
}
