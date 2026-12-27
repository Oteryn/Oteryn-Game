//! NX-7 complete read-only skills projection over the existing fenced owners.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::skill_display::offered;
macro_rules! authority_methods {
    () => {
        fn skill_display_available(&self) -> bool {
            false
        }
        fn skill_display_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _command_id: u64,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn skill_display_page(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
    ) -> Option<Vec<u8>> {
        self.progression()
            .skill_display_page(admitted, command_id)
            .await
    }
}
macro_rules! composed_methods {
    () => {
        fn skill_display_available(&self) -> bool {
            self.active_generation
                .and_then(|active| active.native_gameplay())
                .is_some_and(|native| {
                    native.training_formula().is_some() && native.progression().is_some()
                })
        }
        async fn skill_display_query(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
        ) -> Option<Vec<u8>> {
            self.skill_display_page(admitted, command_id).await
        }
    };
}
pub(super) use composed_methods;
