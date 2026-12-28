//! Registers the house move-out of `oteryn-gameplay-dispatch-house`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use crate::durability::house_disposition::HouseDispositionError;

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_move_out::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn house_move_out_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> HouseMoveOutReply {
        self.house()
            .house_move_out_wire(admitted, id, kind, payload)
            .await
    }

    pub(super) async fn drain_source_house_dispositions(
        &self,
    ) -> Result<(), HouseDispositionError> {
        self.house().drain_source_house_dispositions().await
    }
}

macro_rules! authority_methods {
    () => {
        fn house_move_out_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<
            Output = $crate::gameplay_transport::house_move_out::HouseMoveOutReply,
        > {
            async {
                $crate::gameplay_transport::house_move_out::HouseMoveOutReply::Rejected(
                    oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Unavailable,
                )
            }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn house_move_out_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> house_move_out::HouseMoveOutReply {
            self.house_move_out_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;
