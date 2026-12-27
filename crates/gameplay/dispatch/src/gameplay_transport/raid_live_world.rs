//! Raid placement borrows the existing physical Item/Map transaction and the
//! current Channel creature owner. No detached map snapshot grants a spawn.
mod cake;
mod feroxa_map;
mod feroxa_spectators;
mod pale_count;
#[cfg(test)]
pub(in crate::gameplay_transport) use feroxa_spectators::FeroxaSpectators;
pub(super) use pale_count::PaleCountBlocker;

use super::ComposedFreshAdmission;
#[cfg(test)]
use crate::durability::raid_runner::{CommittedRaidStep, RaidPlacementOutcome};
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::raid_live_world::project_grimvale_portal;
#[cfg(test)]
use oteryn_gameplay_encounter_rules::raid::SelectedRaid;
#[cfg(test)]
use oteryn_gameplay_entities::carrier::RaidSpawnIdentity;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn apply_raid_wave(
        &self,
        step: &CommittedRaidStep,
        selected: &SelectedRaid,
        seed: [u8; 32],
    ) -> Result<Option<Vec<RaidPlacementOutcome>>, ()> {
        self.quests().apply_raid_wave(step, selected, seed).await
    }
}
