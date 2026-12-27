//! Registers the imbuing of `oteryn-gameplay-dispatch-progression`. The use of a shrine of the
//! map stays here.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, UseCommand, UseOutcome};
use super::item_view::{ItemKey, SessionItemView};
use crate::foundation::ExactActorRef;
pub use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement::ImbuementReply;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement::allowance;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement::shrine_picker_reply;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement::{
    IMBUEMENT_ITEM_LOST_ACK, IMBUEMENT_LOST_ACK, IMBUEMENT_WRITE_CHECKOUT_BARRIER,
};
use oteryn_protocol_oteryn::world_object::{UseIntent, WorldObjectTarget};

macro_rules! authority_methods {
    () => {
        fn imbuement_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
            _views: Option<&$crate::gameplay_transport::item_view::SessionItemView>,
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::imbuement::ImbuementReply>
        {
            async { $crate::gameplay_transport::imbuement::ImbuementReply::Rejected }
        }

        fn use_imbuing_shrine(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        ) -> impl std::future::Future<
            Output = Option<$crate::gameplay_transport::connection::UseOutcome>,
        > {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn imbuement_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
            views: Option<&item_view::SessionItemView>,
        ) -> imbuement::ImbuementReply {
            self.imbuement_wire(admitted, id, kind, payload, views)
                .await
        }

        async fn use_imbuing_shrine(
            &self,
            admitted: connection::AdmittedSession,
            target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        ) -> Option<connection::UseOutcome> {
            self.imbuing_shrine_use(admitted, target).await
        }
    };
}
pub(super) use composed_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn imbuing_shrine_use(
        &self,
        admitted: AdmittedSession,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.progression()
            .imbuing_shrine_use(admitted, target)
            .await
    }

    pub(super) async fn use_imbuement_item_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        self.progression()
            .use_imbuement_item_impl(actor, command, intent, source, target)
            .await
    }

    pub(super) async fn imbuement_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
        views: Option<&SessionItemView>,
    ) -> ImbuementReply {
        self.progression()
            .imbuement_wire(admitted, id, kind, payload, views)
            .await
    }
}
