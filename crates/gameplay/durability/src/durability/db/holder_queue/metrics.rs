use super::{HolderQueue, Instant};
use std::time::Duration;

impl HolderQueue {
    /// Count active, refused checkout tickets and find the longest current wait.
    pub(in crate::durability::db) fn waiting_metrics(&self, now: Instant) -> (usize, Duration) {
        let mut depth = 0;
        let mut oldest_wait = Duration::ZERO;
        for waiter in &self.waiters {
            if let Some(since) = waiter.refused_at.filter(|_| waiter.waiting(now)) {
                depth += 1;
                oldest_wait = oldest_wait.max(now.saturating_duration_since(since));
            }
        }
        (depth, oldest_wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durability::db::holder_queue::OwnerKey;

    #[test]
    fn holder_metrics_count_live_waits_from_first_refusal() {
        let mut queue = HolderQueue::default();
        let start = Instant::now();
        let first = OwnerKey::Scoped(1);
        let second = OwnerKey::Scoped(2);
        let ten = Duration::from_millis(10);
        assert!(queue.enqueue(first, start, start + ten * 3));
        assert!(queue.enqueue(second, start + ten, start + ten * 5));
        queue.refused(first, start + ten);
        assert_eq!(queue.waiting_metrics(start + ten * 2), (2, ten * 2));
        queue.served(second);
        assert_eq!(queue.waiting_metrics(start + ten * 2), (1, ten * 2));
        assert_eq!(queue.waiting_metrics(start + ten * 3), (0, Duration::ZERO));
    }
}
