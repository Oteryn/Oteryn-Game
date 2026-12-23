//! Refusal-safe positions shared by all clones of a scoped owner.
use super::ComposedFreshAdmission;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn background_start(&self, lane: &'static str, len: usize) -> usize {
        self.states
            .background_cursors
            .lock()
            .ok()
            .and_then(|cursors| cursors.get(lane).copied())
            .unwrap_or(0)
            % len.max(1)
    }

    /// Rotate a branch containing several units without sharing their grants.
    pub(super) fn background_turn<F: Future>(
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

    pub(super) fn background_unit<F: Future>(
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

/// Temporary measurement: reports each poll of `future` that runs at least 5 ms.
pub(super) fn prof<F: Future>(name: String, future: F) -> impl Future<Output = F::Output> {
    let mut future = Box::pin(future);
    std::future::poll_fn(move |context| {
        let started = std::time::Instant::now();
        let polled = future.as_mut().poll(context);
        let took = started.elapsed();
        if took >= std::time::Duration::from_millis(5) {
            eprintln!("PROF {name} us={}", took.as_micros());
        }
        polled
    })
}
