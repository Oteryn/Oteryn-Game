//! Registers the proficiency receipts of `oteryn-gameplay-dispatch-progression`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency_receipt::house_origin;
use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency_receipt;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency_receipt::offered;
use oteryn_protocol_oteryn::weapon_proficiency_receipt::Request;

macro_rules! authority_methods {
    () => {
        fn authorize_command_receipt_replay(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
        ) -> impl std::future::Future<Output = bool> {
            async { false }
        }

        fn weapon_proficiency_receipt_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _request: oteryn_protocol_oteryn::weapon_proficiency_receipt::Request,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn authorize_command_receipt_replay(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
        ) -> bool {
            $crate::gameplay_transport::weapon_proficiency_receipt::authorize_replay(self, admitted).await
        }

        async fn weapon_proficiency_receipt_query(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
            request: oteryn_protocol_oteryn::weapon_proficiency_receipt::Request,
        ) -> Option<Vec<u8>> {
            $crate::gameplay_transport::weapon_proficiency_receipt::execute(self, admitted, request)
                .await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn receipt_controller_current(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> bool {
    weapon_proficiency_receipt::receipt_controller_current(&owner.progression(), admitted).await
}

pub(super) async fn authorize_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> bool {
    weapon_proficiency_receipt::authorize_replay(&owner.progression(), admitted).await
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: Request,
) -> Option<Vec<u8>> {
    weapon_proficiency_receipt::execute(&owner.progression(), admitted, request).await
}
