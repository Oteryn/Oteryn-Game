//! Registers the party effects of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
pub(super) use oteryn_gameplay_dispatch_social::gameplay_transport::party_effects::offered;

macro_rules! authority_methods {
    () => {
        fn party_effects_available(&self) -> bool {
            false
        }
        fn party_effects_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _command_id: u64,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn party_effects_available(&self) -> bool {
            true
        }
        async fn party_effects_query(
            &self,
            admitted: connection::AdmittedSession,
            _command_id: u64,
        ) -> Option<Vec<u8>> {
            self.party_effects_page(admitted).await
        }
    };
}
pub(super) use composed_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn party_effects_page(&self, admitted: AdmittedSession) -> Option<Vec<u8>> {
        self.social().party_effects_page(admitted).await
    }
}
