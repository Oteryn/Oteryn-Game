//! Registers the shared hunt of `oteryn-gameplay-dispatch-social`.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::analyser_party::HuntRequest;

macro_rules! authority_methods {
    () => {
        fn analyser_party_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _command_id: u64,
            _command_type: u32,
            _request: oteryn_protocol_oteryn::analyser_party::HuntRequest,
            _view: &mut $crate::gameplay_transport::party_command::SessionPartyView,
        ) -> impl std::future::Future<
            Output = Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail>,
        > {
            async { Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Unavailable) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn analyser_party_query(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
            command_type: u32,
            request: oteryn_protocol_oteryn::analyser_party::HuntRequest,
            view: &mut $crate::gameplay_transport::party_command::SessionPartyView,
        ) -> Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
            self.analyser_party_page(admitted, command_id, command_type, request, view)
                .await
        }
    };
}
pub(super) use composed_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn analyser_party_page(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        request: HuntRequest,
        view: &mut super::party_command::SessionPartyView,
    ) -> Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
        self.social()
            .analyser_party_page(admitted, command_id, command_type, request, view)
            .await
    }
}
