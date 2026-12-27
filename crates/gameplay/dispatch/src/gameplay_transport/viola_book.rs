//! Current Book of Wisdom chest: exact committed selector and five-minute personal repeat.
use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_viola_book(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_viola_book(actor, command, map, target)
            .await
    }
}
