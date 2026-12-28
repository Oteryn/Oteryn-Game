//! Registers the house rotation of `oteryn-gameplay-dispatch-house`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_protocol_oteryn::house_rotation as wire;

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_rotation::*;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: wire::Request,
) -> Option<wire::Reply> {
    oteryn_gameplay_dispatch_house::gameplay_transport::house_rotation::execute(
        &owner.house(),
        admitted,
        id,
        request,
    )
    .await
}

macro_rules! authority_methods {
    () => {
        fn house_rotation_available(&self)->bool{false}
        fn house_rotation(&self,_:$crate::gameplay_transport::connection::AdmittedSession,_:u64,_:oteryn_protocol_oteryn::house_rotation::Request)
        ->impl std::future::Future<Output=Option<oteryn_protocol_oteryn::house_rotation::Reply>> {async{None}}
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn house_rotation_available(&self) -> bool {
            self.bundle_map().is_some()
                && self
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .is_some()
        }
        async fn house_rotation(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            request: oteryn_protocol_oteryn::house_rotation::Request,
        ) -> Option<oteryn_protocol_oteryn::house_rotation::Reply> {
            house_rotation::execute(self, admitted, id, request).await
        }
    };
}
pub(super) use composed_methods;
