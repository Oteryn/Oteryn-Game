//! The fixed ladders of `oteryn-gameplay-dispatch-movement`.
use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use crate::foundation::ExactActorRef;
use crate::map::boot::BundleMap;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_bundle_ladder(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.movement()
            .use_bundle_ladder(actor, command, map, target)
            .await
    }
}
