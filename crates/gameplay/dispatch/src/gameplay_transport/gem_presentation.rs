//! Registers the gem catalogue of `oteryn-gameplay-dispatch-progression`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_gameplay_dispatch_progression::gameplay_transport::gem_presentation;
use oteryn_protocol_oteryn::gem_presentation as wire;

macro_rules! authority_methods {
    () => {
        fn gem_presentation_available(&self) -> bool {
            false
        }
        fn gem_presentation_query(
            &self,
            _a: $crate::gameplay_transport::connection::AdmittedSession,
            _r: oteryn_protocol_oteryn::gem_presentation::Request,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn gem_presentation_available(&self) -> bool {
            oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded().is_ok()
        }
        async fn gem_presentation_query(
            &self,
            a: connection::AdmittedSession,
            r: oteryn_protocol_oteryn::gem_presentation::Request,
        ) -> Option<Vec<u8>> {
            gem_presentation::execute(self, a, r).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: AdmittedSession,
    r: wire::Request,
) -> Option<Vec<u8>> {
    gem_presentation::execute(&owner.progression(), a, r).await
}
