//! The loyalty of a session's combat build. The display is in `oteryn-gameplay-dispatch-progression`.
use super::task_board::host::{AdmittedSession, ComposedFreshAdmission};
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::loyalty_skills::offered;

macro_rules! authority_methods {
    () => {
        fn loyalty_skills_available(&self) -> bool {
            false
        }
        fn loyalty_skills_query(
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
    pub(super) async fn loyalty_skills_page(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
    ) -> Option<Vec<u8>> {
        self.progression()
            .loyalty_skills_page(admitted, command_id)
            .await
    }
}

macro_rules! composed_methods {
    () => {
        fn loyalty_skills_available(&self) -> bool {
            self.active_generation
                .and_then(|active| active.native_gameplay())
                .and_then(|native| native.training_formula())
                .is_some()
        }
        async fn loyalty_skills_query(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
        ) -> Option<Vec<u8>> {
            self.loyalty_skills_page(admitted, command_id).await
        }
    };
}
pub(super) use composed_methods;
