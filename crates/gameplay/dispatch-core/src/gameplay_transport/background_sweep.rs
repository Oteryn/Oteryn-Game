//! Core part of `gameplay_transport::background_sweep`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::gameplay_transport::AdmissionOwners;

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

impl AdmissionOwners<'_, '_, '_> {
    pub fn background_start(&self, lane: &'static str, len: usize) -> usize {
        self.states
            .background_cursors
            .lock()
            .ok()
            .and_then(|cursors| cursors.get(lane).copied())
            .unwrap_or(0)
            % len.max(1)
    }

    pub fn background_unit<F: Future>(
        &self,
        lane: &'static str,
        next: usize,
        future: F,
    ) -> impl Future<Output = F::Output> {
        // Boxed before the async body: an async fn stores its argument in its own layout.
        let future = Box::pin(future);
        async move {
            let (output, acquired) = self.root.with_background_operation_progress(future).await;
            if acquired && let Ok(mut cursors) = self.states.background_cursors.lock() {
                cursors.insert(lane, next);
            }
            output
        }
    }
}
