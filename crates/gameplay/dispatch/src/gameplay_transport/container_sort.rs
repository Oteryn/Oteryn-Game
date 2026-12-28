//! Container reorder composition: the item loop remains the only order writer.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::container_sort::Request;

macro_rules! authority_methods {
    () => {
        fn container_sort_replay(
            &self,
            _admitted: AdmittedSession,
            _id: u64,
            _request: oteryn_protocol_oteryn::container_sort::Request,
        ) -> impl std::future::Future<Output = Option<Option<bool>>> {
            async { Some(None) }
        }
        fn container_sort(
            &self,
            _admitted: AdmittedSession,
            _id: u64,
            _target: [u8; 16],
            _request: oteryn_protocol_oteryn::container_sort::Request,
        ) -> impl std::future::Future<Output = Option<bool>> {
            async { Some(false) }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn container_sort_replay(
            &self,
            admitted: AdmittedSession,
            id: u64,
            request: oteryn_protocol_oteryn::container_sort::Request,
        ) -> Option<Option<bool>> {
            let fence = admitted.item_fence?;
            self.root
                .read_item_loop_container_sort_receipt(
                    self.character,
                    fence.character_id,
                    crate::foundation::CommandRef::new(
                        admitted.game_session_id,
                        crate::foundation::CommandId::new(id).ok()?,
                    ),
                    None,
                    request,
                )
                .await
                .ok()
        }
        async fn container_sort(
            &self,
            admitted: AdmittedSession,
            id: u64,
            target: [u8; 16],
            request: oteryn_protocol_oteryn::container_sort::Request,
        ) -> Option<bool> {
            container_sort::execute(self, admitted, id, target, request).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    target: [u8; 16],
    request: Request,
) -> Option<bool> {
    oteryn_gameplay_dispatch_items::gameplay_transport::container_sort::execute(
        &owner.items(),
        admitted,
        id,
        target,
        request,
    )
    .await
}
