//! Registers the hireling management of `oteryn-gameplay-dispatch-npc`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_protocol_oteryn::hireling::management as wire;

pub(super) use oteryn_gameplay_dispatch_npc::gameplay_transport::hireling_management::*;

macro_rules! authority_methods {
    () => {
        fn hireling_management_available(&self) -> bool {
            false
        }
        fn hireling_management(
            &self,
            _: $crate::gameplay_transport::connection::AdmittedSession,
            _: u64,
            _: oteryn_protocol_oteryn::hireling::management::Request,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn hireling_management_available(&self) -> bool {
            self.hireling_available()
        }
        async fn hireling_management(
            &self,
            admitted: connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::hireling::management::Request,
        ) -> Option<Vec<u8>> {
            hireling_management::execute(self, admitted, command, request).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    request: wire::Request,
) -> Option<Vec<u8>> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::hireling_management::execute(
        &owner.npc(),
        admitted,
        command,
        request,
    )
    .await
}
