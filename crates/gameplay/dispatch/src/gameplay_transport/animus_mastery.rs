//! Registers the mastery query of `oteryn-gameplay-dispatch-progression`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::animus_mastery::offered;

macro_rules! authority_methods {
    () => {
        fn animus_mastery_available(&self) -> bool {
            false
        }
        fn animus_mastery_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _page: oteryn_protocol_oteryn::animus_mastery::AnimusPage,
            _include_xp: bool,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn animus_mastery_available(&self) -> bool {
            // Query readiness belongs to the durable reader. Already-earned masteries
            // remain visible while the separate Soulpit acquisition owner is unavailable.
            true
        }
        async fn animus_mastery_query(
            &self,
            admitted: connection::AdmittedSession,
            page: oteryn_protocol_oteryn::animus_mastery::AnimusPage,
            include_xp: bool,
        ) -> Option<Vec<u8>> {
            self.animus_mastery_page(admitted, page, include_xp).await
        }
    };
}
pub(super) use composed_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn animus_mastery_page(
        &self,
        admitted: AdmittedSession,
        page: oteryn_protocol_oteryn::animus_mastery::AnimusPage,
        include_xp: bool,
    ) -> Option<Vec<u8>> {
        self.progression()
            .animus_mastery_page(admitted, page, include_xp)
            .await
    }
}
