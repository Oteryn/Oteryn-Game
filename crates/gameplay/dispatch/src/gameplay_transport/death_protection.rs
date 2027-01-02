//! C20c: current-session read of the latest death's immutable protection consumption.
use super::capabilities::OfferedCapability;
use oteryn_protocol_oteryn::death_protection::{
    CAPABILITY_COMBAT_OCCURRENCES_V1, CAPABILITY_DEATH_AND_BLESSINGS_V1,
    CAPABILITY_DEATH_OUTCOME_V1, CAPABILITY_DEATH_PROTECTION_V1,
};

pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| {
            available
                || !matches!(
                    entry.id,
                    CAPABILITY_DEATH_PROTECTION_V1
                        | CAPABILITY_DEATH_AND_BLESSINGS_V1
                        | CAPABILITY_COMBAT_OCCURRENCES_V1
                        | CAPABILITY_DEATH_OUTCOME_V1
                )
        })
        .collect()
}

macro_rules! authority_methods {
    () => {
        fn death_protection_available(&self) -> bool {
            false
        }
        fn death_protection_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _report: bool,
            _details: bool,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn death_protection_available(&self) -> bool {
            true
        }
        async fn death_protection_query(
            &self,
            admitted: connection::AdmittedSession,
            report: bool,
            details: bool,
        ) -> Option<Vec<u8>> {
            self.death_details_page(admitted, report, details).await
        }
    };
}
pub(super) use composed_methods;
