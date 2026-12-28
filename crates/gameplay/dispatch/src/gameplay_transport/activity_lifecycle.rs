//! The existing scoped owners drive boss deadlines and completed-room cleanup.
//! All returns use retained native/durable tokens; this pass invents neither
//! client command ids nor assignments. Each Ground pass is one bounded step.
use super::ComposedFreshAdmission;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Every lifecycle step, the durable traversals included, as the tests drive it directly.
    #[cfg(test)]
    pub(super) async fn activity_lifecycle_pass(&self) -> Result<(), ()> {
        self.activity_lifecycle_pass_with(true).await
    }

    #[cfg(test)]
    pub(super) async fn activity_lifecycle_pass_with(&self, durable_scan: bool) -> Result<(), ()> {
        self.activities()
            .activity_lifecycle_pass_with(durable_scan)
            .await
    }
}
