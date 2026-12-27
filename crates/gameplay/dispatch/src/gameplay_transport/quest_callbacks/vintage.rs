//! Physical mould USE and vat STEP on the retained winterberry cellar tiles.
use super::*;
use crate::gameplay_transport::world_map::MapObjectTarget;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_vintage_mould(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &MapObjectTarget<()>,
        selected_item: Option<[u8; 16]>,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_vintage_mould(actor, command, map, target, selected_item)
            .await
    }
}
