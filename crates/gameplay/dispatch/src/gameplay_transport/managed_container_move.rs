use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::item_loop_move::managed_container_move::{Request, ResultView};

macro_rules! authority_methods {
    () => {
        fn managed_container_move(
            &self,
            _admitted: AdmittedSession,
            _id: u64,
            _request: crate::durability::item_loop_move::managed_container_move::Request,
        ) -> impl std::future::Future<
            Output = Result<
                Option<crate::durability::item_loop_move::managed_container_move::ResultView>,
                (),
            >,
        > {
            async { Ok(None) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn managed_container_move(
            &self,
            admitted: AdmittedSession,
            id: u64,
            request: crate::durability::item_loop_move::managed_container_move::Request,
        ) -> Result<Option<crate::durability::item_loop_move::managed_container_move::ResultView>, ()> {
            managed_container_move::execute(self, admitted, id, request).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: Request,
) -> Result<Option<ResultView>, ()> {
    oteryn_gameplay_dispatch_items::gameplay_transport::managed_container_move::execute(
        &owner.items(),
        admitted,
        id,
        request,
    )
    .await
}
