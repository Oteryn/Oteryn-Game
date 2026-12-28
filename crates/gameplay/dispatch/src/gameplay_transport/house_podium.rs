//! Registers the house podiums of `oteryn-gameplay-dispatch-house`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use crate::durability::command_replay::ReceiptKey;

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_podium::*;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: Request,
    receipt: ReceiptKey<'_>,
) -> Option<Vec<u8>> {
    oteryn_gameplay_dispatch_house::gameplay_transport::house_podium::execute(
        &owner.house(),
        admitted,
        request,
        receipt,
    )
    .await
}

macro_rules! authority_methods {
    () => {
        fn house_podium_available(&self) -> bool {
            false
        }
        fn house_podium_approach(
            &self,
            _: $crate::gameplay_transport::connection::AdmittedSession,
            _: [u8; 16],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::house_podium::Approach> {
            async { $crate::gameplay_transport::house_podium::Approach::Unavailable }
        }
        fn house_podium(
            &self,
            _: $crate::gameplay_transport::connection::AdmittedSession,
            _: $crate::gameplay_transport::house_podium::Request,
            _: $crate::durability::command_replay::ReceiptKey<'_>,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn house_podium_available(&self) -> bool {
            true
        }
        async fn house_podium_approach(
            &self,
            admitted: connection::AdmittedSession,
            item: [u8; 16],
        ) -> house_podium::Approach {
            self.plan_house_podium_approach(admitted, item).await
        }
        async fn house_podium(
            &self,
            admitted: connection::AdmittedSession,
            request: house_podium::Request,
            receipt: $crate::durability::command_replay::ReceiptKey<'_>,
        ) -> Option<Vec<u8>> {
            house_podium::execute(self, admitted, request, receipt).await
        }
    };
}
pub(super) use composed_methods;
