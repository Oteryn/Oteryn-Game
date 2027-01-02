//! D113/D135 and NIGHT-W1 decision 11: corpse deadlines are independent of ordinary Ground.
use super::ComposedFreshAdmission;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drain_due_corpses(&self) {
        self.monsters().drain_due_corpses().await;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) async fn drain_corpse_deadlines(&self) {
        self.monsters().drain_corpse_deadlines().await;
    }

    #[cfg(test)]
    #[cfg(any(test, feature = "test-support"))]
    pub(super) async fn drain_corpse_deadline_batch(&self, budget: usize) {
        self.monsters().drain_corpse_deadline_batch(budget).await;
    }
}
