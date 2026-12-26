//! Core part of `gameplay_transport::background_sweep`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    /// Rotate a branch containing several units without sharing their grants.
    pub fn background_turn<F: Future>(
        &self,
        lane: &'static str,
        next: usize,
        future: F,
    ) -> impl Future<Output = F::Output> {
        // Boxed before the async body: an async fn stores its argument in its own layout.
        let future = Box::pin(future);
        async move {
            let (output, acquired) = self.root.with_background_sweep_progress(future).await;
            if acquired && let Ok(mut cursors) = self.states.background_cursors.lock() {
                cursors.insert(lane, next);
            }
            output
        }
    }
}
