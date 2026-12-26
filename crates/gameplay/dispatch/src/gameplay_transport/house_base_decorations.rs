//! The base decorations of `oteryn-gameplay-dispatch-house`.
use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use super::session_ingress::RotationReply;
use super::world_map::HouseBaseMapEntry;
use crate::durability::DurabilityError;
use crate::durability::consume_transform::HouseActionContext;
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn house_base_decoration_facts(
        &self,
        context: &HouseActionContext,
        bundle: [u8; 32],
    ) -> Option<Vec<HouseBaseMapEntry>> {
        self.house()
            .house_base_decoration_facts(context, bundle)
            .await
    }

    pub(super) async fn house_base_decoration_facts_checked(
        &self,
        context: &HouseActionContext,
        bundle: [u8; 32],
    ) -> Result<Option<Vec<HouseBaseMapEntry>>, DurabilityError> {
        self.house()
            .house_base_decoration_facts_checked(context, bundle)
            .await
    }

    pub(super) async fn use_house_base_decoration(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.house()
            .use_house_base_decoration(actor, command, target)
            .await
    }

    pub(super) async fn rotate_house_base_decoration(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
        reply: RotationReply,
        generic_wire: Option<&[u8]>,
    ) -> Option<UseOutcome> {
        self.house()
            .rotate_house_base_decoration(actor, command, target, reply, generic_wire)
            .await
    }
}
