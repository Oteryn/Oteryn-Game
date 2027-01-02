//! Registers the house sale of `oteryn-gameplay-dispatch-house`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_sale::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn house_sale_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> HouseSaleReply {
        self.house().house_sale_wire(admitted, id, payload).await
    }
}

macro_rules! authority_methods {
    () => {
        fn house_sale_command(&self,_admitted:$crate::gameplay_transport::connection::AdmittedSession,_id:u64,_payload:&[u8])
        ->impl std::future::Future<Output=$crate::gameplay_transport::house_sale::HouseSaleReply> {
            async {$crate::gameplay_transport::house_sale::HouseSaleReply::Rejected}
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn house_sale_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> house_sale::HouseSaleReply {
            self.house_sale_wire(admitted, id, payload).await
        }
    };
}
pub(super) use composed_methods;
