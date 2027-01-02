//! Depot search composition: retrieval withdraws a supply-stash balance, or moves the
//! depot and Inbox items through the item-loop batch owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::DurabilityError;
use oteryn_protocol_oteryn::depot_search::{CAPABILITY_DEPOT_SEARCH_LOCATIONS_V1, Reply, Request};

pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::depot_search::{
    recover_retrieval, rejected, settled_reply,
};

pub(super) fn offer_locations(
    offers: &[super::capabilities::OfferedCapability],
    available: bool,
) -> Vec<super::capabilities::OfferedCapability> {
    offers
        .iter()
        .copied()
        .filter(|offer| available || offer.id != CAPABILITY_DEPOT_SEARCH_LOCATIONS_V1)
        .collect()
}

macro_rules! authority_methods {
    () => {
        fn depot_search_locations_available(&self) -> bool {
            false
        }

        fn depot_search_command(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command: u64,
            _request: oteryn_protocol_oteryn::depot_search::Request,
        ) -> impl std::future::Future<Output = oteryn_protocol_oteryn::depot_search::Reply> {
            async { $crate::gameplay_transport::depot_search::rejected() }
        }

        fn depot_search_on_wire(
            &self,
            actor: $crate::foundation::ExactActorRef,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::depot_search::Request,
            _wire: &[u8],
        ) -> impl std::future::Future<
            Output = Result<oteryn_protocol_oteryn::depot_search::Reply, $crate::durability::DurabilityError>,
        > {
            async move { Ok(self.depot_search_command(actor, admitted, command, request).await) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn depot_search_locations_available(&self) -> bool {
            self.bundle_map().is_some()
        }

        async fn depot_search_command(
            &self,
            actor: $crate::foundation::ExactActorRef,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::depot_search::Request,
        ) -> oteryn_protocol_oteryn::depot_search::Reply {
            depot_search::execute(self, actor, admitted, command, request, None)
                .await
                .unwrap_or_else(|_| depot_search::rejected())
        }

        async fn depot_search_on_wire(
            &self,
            actor: $crate::foundation::ExactActorRef,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::depot_search::Request,
            wire: &[u8],
        ) -> Result<oteryn_protocol_oteryn::depot_search::Reply, crate::durability::DurabilityError> {
            depot_search::execute(self, actor, admitted, command, request, Some(wire)).await
        }
    };
}
pub(super) use composed_methods;

/// An error is the failure of a read made before any write, or a retrieval whose commit has an
/// unknown result. Every other failed retrieval is a rejection.
pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    admitted: AdmittedSession,
    command: u64,
    request: Request,
    wire: Option<&[u8]>,
) -> Result<Reply, DurabilityError> {
    oteryn_gameplay_dispatch_items::gameplay_transport::depot_search::execute(
        &owner.items(),
        actor,
        admitted,
        command,
        request,
        wire,
    )
    .await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use oteryn_gameplay_dispatch_items::gameplay_transport::depot_search::retrieval_amount;

    #[test]
    fn retrieval_selects_one_or_the_complete_balance() {
        assert_eq!(retrieval_amount(62, false), Some(1));
        assert_eq!(retrieval_amount(62, true), Some(62));
        assert_eq!(retrieval_amount(0, true), None);
    }
}
