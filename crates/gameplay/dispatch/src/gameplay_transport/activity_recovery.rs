//! Authenticated activity-session routing and authoritative scope projection.
//! Historical links and authored cells never restore control or reset live state.
use super::{
    ComposedFreshAdmission,
    connection::{ActivityScopeProjection, AdmittedSession},
};

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::activity_recovery::projection_refusal;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn project_activity_scope(
        &self,
        admitted: AdmittedSession,
    ) -> Result<ActivityScopeProjection, ()> {
        self.activities().project_activity_scope(admitted).await
    }
}
