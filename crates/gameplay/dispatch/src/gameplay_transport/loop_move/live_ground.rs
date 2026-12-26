//! The kept Ground read of `oteryn-gameplay-dispatch-movement`.
use super::*;
use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move::live_ground as package;

pub(in crate::gameplay_transport) async fn live_ground(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    base: &Arc<WorldBase>,
    index: &ItemDefinitionIndex,
) -> Option<Arc<LoopGroundOverlay>> {
    package::live_ground(&owner.movement(), base, index).await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn keep_ground_read(&self) {
        self.movement().keep_ground_read().await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn refresh_ground(&self) -> Option<()> {
        self.movement().refresh_ground().await
    }
}
