//! Channel effects of the node's durable raid firings. The existing monster,
//! Item/Map and server-message owners perform every physical effect.
use super::ComposedFreshAdmission;
#[cfg(test)]
use crate::durability::raid_runner::{
    CommittedRaidAction, CommittedRaidStep, RaidFiringCursor, RaidStepIdentity,
};
#[cfg(test)]
use crate::foundation::ScopeOwnershipGeneration;
#[cfg(test)]
use crate::monster_owner_cycle::respawn_job::RespawnExit;
#[cfg(test)]
use oteryn_foundation::CancellationToken;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::raid_live::RaidEffectProgress;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::raid_live::advance_feroxa_forms;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::raid_live::continue_feroxa_death;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::raid_live::{
    FiringDiscovery, RoundPause, creature_identity, dead_bosses, follows_source_clock,
    has_unrecorded_death, next_page_firing, next_source_time,
};
#[cfg(test)]
use oteryn_gameplay_encounter_rules::raid::{MAX_CANDIDATES, RaidCatalogue, SelectedRaid};
#[cfg(test)]
use oteryn_gameplay_entities::{RaidCreatureStatus, RaidSpawnIdentity, RaidSpawnOutcome};
#[cfg(test)]
use std::collections::{BTreeSet, VecDeque};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn drive_raid_firing(
        &self,
        firing: [u8; 16],
        key: &crate::content::ProductionKey,
        catalogue: &RaidCatalogue,
        seed: [u8; 32],
        now_ms: i64,
        progress: &mut RaidEffectProgress,
    ) -> Result<(), ()> {
        self.quests()
            .drive_raid_firing(firing, key, catalogue, seed, now_ms, progress)
            .await
    }

    #[cfg(test)]
    pub(super) async fn run_raid_effects(&self, shutdown: &CancellationToken) -> RespawnExit {
        self.quests().run_raid_effects(shutdown).await
    }

    #[cfg(test)]
    pub(super) async fn run_raid_effects_with_clock(
        &self,
        shutdown: &CancellationToken,
        clock: &(dyn Fn() -> Option<i64> + Sync),
    ) -> RespawnExit {
        self.quests()
            .run_raid_effects_with_clock(shutdown, clock)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "raid_live_tests.rs"]
mod tests;
