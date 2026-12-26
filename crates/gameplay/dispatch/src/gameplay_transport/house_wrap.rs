//! Registers the furniture wrapping of `oteryn-gameplay-dispatch-house`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_protocol_oteryn::house_wrap as wire;

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_wrap::*;

pub(super) mod catalogue {
    use super::*;

    pub(in crate::gameplay_transport) async fn read(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
        page: u16,
    ) -> Option<Result<wire::Catalogue, wire::Refusal>> {
        oteryn_gameplay_dispatch_house::gameplay_transport::house_wrap::catalogue::read(
            &owner.house(),
            admitted,
            page,
        )
        .await
    }
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    request: wire::Request,
) -> Option<wire::Reply> {
    oteryn_gameplay_dispatch_house::gameplay_transport::house_wrap::execute(
        &owner.house(),
        admitted,
        command,
        request,
    )
    .await
}

macro_rules! authority_methods {
    () => {
        fn house_wrap_available(&self) -> bool {
            false
        }
        fn house_furniture_catalogue(
            &self,
            _: $crate::gameplay_transport::connection::AdmittedSession,
            _: u16,
        ) -> impl std::future::Future<
            Output = Option<
                Result<
                    oteryn_protocol_oteryn::house_wrap::Catalogue,
                    oteryn_protocol_oteryn::house_wrap::Refusal,
                >,
            >,
        > {
            async { None }
        }
        fn house_wrap(
            &self,
            _: $crate::gameplay_transport::connection::AdmittedSession,
            _: u64,
            _: oteryn_protocol_oteryn::house_wrap::Request,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::house_wrap::Reply>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn house_wrap_available(&self) -> bool {
            self.bundle_map().is_some()
                && self
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .is_some()
        }
        async fn house_furniture_catalogue(
            &self,
            admitted: connection::AdmittedSession,
            page: u16,
        ) -> Option<
            Result<
                oteryn_protocol_oteryn::house_wrap::Catalogue,
                oteryn_protocol_oteryn::house_wrap::Refusal,
            >,
        > {
            house_wrap::catalogue::read(self, admitted, page).await
        }
        async fn house_wrap(
            &self,
            admitted: connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::house_wrap::Request,
        ) -> Option<oteryn_protocol_oteryn::house_wrap::Reply> {
            house_wrap::execute(self, admitted, command, request).await
        }
    };
}
pub(super) use composed_methods;
