//! Delivery of Grizzly's earned holy icon uses the existing item MINT owner.
//! An actual NPC CommandRef supplies the cause; relog never invents a client command.

use super::ComposedFreshAdmission;
use super::connection::UseCommand;
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::UseDisposition;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn deliver_grizzly_reward(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Option<UseDisposition> {
        self.quests().deliver_grizzly_reward(actor, command).await
    }
}
