//! Fenced, target-owned Exiva mode and player allow-list editing.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_protocol_oteryn::exiva::Request;

macro_rules! authority_methods {
    () => {
        fn exiva_settings(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command: u64,
            _request: oteryn_protocol_oteryn::exiva::Request,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { Some(vec![0]) }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn exiva_settings(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::exiva::Request,
        ) -> Option<Vec<u8>> {
            exiva_settings::execute(self, admitted, command, request).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    request: Request,
) -> Option<Vec<u8>> {
    oteryn_gameplay_dispatch_social::gameplay_transport::exiva_settings::execute(
        &owner.social(),
        admitted,
        command_id,
        request,
    )
    .await
}
