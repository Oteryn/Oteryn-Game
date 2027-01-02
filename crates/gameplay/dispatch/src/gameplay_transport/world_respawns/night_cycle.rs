//! Bounded dusk-to-dawn populations on the Channel respawn owner.
use super::{ComposedFreshAdmission, RespawnExit};
use crate::foundation::ChannelRuntimeV1;
use oteryn_gameplay_dispatch_quests::gameplay_transport::world_respawns::night_cycle as package;

#[derive(Default)]
pub(in crate::gameplay_transport) struct NightCycle(package::NightCycle);

impl NightCycle {
    pub(in crate::gameplay_transport) fn tick_stag(
        &mut self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        runtime: &mut ChannelRuntimeV1,
        utc_ms: Option<u64>,
    ) -> Result<(), RespawnExit> {
        self.0.tick_stag(&owner.quests(), runtime, utc_ms)
    }
}
