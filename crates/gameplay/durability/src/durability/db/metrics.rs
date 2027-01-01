use super::{DurabilityRoot, TokioInstant};
use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub struct HolderPoolMetrics {
    pub size: u32,
    pub idle: usize,
    pub waiting: usize,
    pub oldest_wait: Duration,
}

impl DurabilityRoot {
    /// Sample the root pool and its checkout queue without acquiring a connection.
    #[must_use]
    pub fn holder_pool_metrics(&self) -> Option<HolderPoolMetrics> {
        let (waiting, oldest_wait) = self
            .holder_queue
            .try_lock()
            .ok()?
            .waiting_metrics(TokioInstant::now());
        Some(HolderPoolMetrics {
            size: self.pool.size(),
            idle: self.pool.num_idle(),
            waiting,
            oldest_wait,
        })
    }
}
