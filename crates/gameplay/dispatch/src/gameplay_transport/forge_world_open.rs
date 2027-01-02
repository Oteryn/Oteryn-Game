//! Read the clicked Forge object through the same stack composition as the map view.

use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_protocol_oteryn::forge_world_open::{Request, Status};

pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::forge_world_open::selected;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::forge_world_open::{
    inspect_tile, reachable_tile, stack_projection,
};

macro_rules! authority_methods {
    () => {
        fn forge_world_open(
            &self,
            _admitted: AdmittedSession,
            _request: oteryn_protocol_oteryn::forge_world_open::Request,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::forge_world_open::Status>>
        {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn forge_world_open(
            &self,
            admitted: AdmittedSession,
            request: oteryn_protocol_oteryn::forge_world_open::Request,
        ) -> Option<oteryn_protocol_oteryn::forge_world_open::Status> {
            forge_world_open::observe(self, admitted, request)
        }
    };
}
pub(super) use composed_methods;

pub(super) fn observe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: Request,
) -> Option<Status> {
    oteryn_gameplay_dispatch_items::gameplay_transport::forge_world_open::observe(
        &owner.items(),
        admitted,
        request,
    )
}
