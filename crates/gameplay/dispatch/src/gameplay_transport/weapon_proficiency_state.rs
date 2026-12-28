//! Registers the proficiency shaping state of `oteryn-gameplay-dispatch-progression`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency_state;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::weapon_proficiency_state::offered;

macro_rules! authority_methods {
    () => {
        fn weapon_proficiency_state_available(&self) -> bool {
            false
        }
        fn weapon_proficiency_state_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _definition: u32,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn weapon_proficiency_state_available(&self) -> bool {
            self.proficiency_catalogue.is_some()
                && self
                    .active_generation
                    .and_then(|active| active.native_gameplay())
                    .is_some()
        }
        async fn weapon_proficiency_state_query(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
            definition: u32,
        ) -> Option<Vec<u8>> {
            $crate::gameplay_transport::weapon_proficiency_state::execute(
                self, admitted, definition,
            )
            .await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: u32,
) -> Option<Vec<u8>> {
    weapon_proficiency_state::execute(&owner.progression(), admitted, definition).await
}
