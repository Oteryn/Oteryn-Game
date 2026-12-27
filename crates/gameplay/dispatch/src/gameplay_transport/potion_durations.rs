//! NX-8 W09: read the active effect owners, never activation receipt history.
use super::capabilities::OfferedCapability;
use oteryn_protocol_oteryn::potion_durations::CAPABILITY_POTION_DURATIONS_V1;

pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| available || entry.id != CAPABILITY_POTION_DURATIONS_V1)
        .collect()
}
macro_rules! authority_methods {
    () => {
        fn potion_durations_available(&self) -> bool {
            false
        }
        fn potion_durations_query(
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
        fn potion_durations_available(&self) -> bool {
            true
        }
        async fn potion_durations_query(
            &self,
            admitted: connection::AdmittedSession,
            _command_id: u64,
        ) -> Option<Vec<u8>> {
            self.potion_durations_page(admitted).await
        }
    };
}
pub(super) use composed_methods;
