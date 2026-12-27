//! Value-free monster plates derive occupancy from the current creature carrier.
use super::*;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::monsters::settle_authored_monster_puzzles;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::monsters::settle_monster_puzzles;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn attempt_weapon_destruction_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        spawn: &world_callbacks::EncounterMonster,
    ) {
        self.quests()
            .attempt_weapon_destruction_spawn(runtime, map, spawn);
    }
}
