use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::DurabilityError;
use crate::durability::character_stash::container::{Request, ResultView};

macro_rules! authority_methods {
    () => {
        fn stash_container(
            &self,
            _admitted: AdmittedSession,
            _id: u64,
            _request: crate::durability::character_stash::container::Request,
        ) -> impl std::future::Future<
            Output = Result<
                Option<crate::durability::character_stash::container::ResultView>,
                crate::durability::DurabilityError,
            >,
        > {
            async { Ok(None) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn stash_container(
            &self,
            admitted: AdmittedSession,
            id: u64,
            request: crate::durability::character_stash::container::Request,
        ) -> Result<
            Option<crate::durability::character_stash::container::ResultView>,
            crate::durability::DurabilityError,
        > {
            stash_container::execute(self, admitted, id, request).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: Request,
) -> Result<Option<ResultView>, DurabilityError> {
    oteryn_gameplay_dispatch_items::gameplay_transport::stash_container::execute(
        &owner.items(),
        admitted,
        id,
        request,
    )
    .await
}
