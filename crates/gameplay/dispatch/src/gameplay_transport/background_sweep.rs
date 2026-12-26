//! Refusal-safe positions shared by all clones of a scoped owner.

use super::ComposedFreshAdmission;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn background_start(&self, lane: &'static str, len: usize) -> usize {
        self.owners.background_start(lane, len)
    }

    pub(super) fn background_unit<F: Future>(
        &self,
        lane: &'static str,
        next: usize,
        future: F,
    ) -> impl Future<Output = F::Output> {
        self.owners.background_unit(lane, next, future)
    }
}
