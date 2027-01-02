//! Soulpit uses the existing world owner, independently of connected player loops.
use super::super::ComposedFreshAdmission;
use crate::monster_owner_cycle::respawn_job::RespawnExit;
use oteryn_foundation::CancellationToken;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn run_soulpits(
        &self,
        shutdown: &CancellationToken,
    ) -> RespawnExit {
        self.activities().run_soulpits(shutdown).await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::cadence::{
        wait_for_discovery_retry, wait_for_wake,
    };
    use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::handoff_owner::{
        READ_RETRY_MICROS, SoulpitWake,
    };
    use std::cell::Cell;
    use std::time::Duration;
    use tokio::sync::Notify;
    use tokio::time::Instant;

    #[tokio::test(start_paused = true)]
    async fn busy_discovery_without_rooms_retries_at_the_next_backoff() {
        let start = Instant::now();
        let returned = Notify::new();
        wait_for_wake(
            SoulpitWake::DiscoveryBusy {
                room_due: None,
                refused_at: 0,
            },
            1_000_000,
            0,
            || false,
            || returned.notified(),
        )
        .await;
        let backoff = Duration::from_micros(READ_RETRY_MICROS);
        assert!(start.elapsed() >= backoff && start.elapsed() < backoff + Duration::from_millis(2));
    }

    #[tokio::test(start_paused = true)]
    async fn busy_discovery_retries_immediately_if_holder_returned_before_wait() {
        let start = Instant::now();
        let returned = Notify::new();
        let wake = SoulpitWake::DiscoveryBusy {
            room_due: None,
            refused_at: 0,
        };
        tokio::time::advance(Duration::from_millis(4)).await;
        returned.notify_waiters();
        let returned_at = Instant::now();

        wait_for_wake(wake, 1_000_000, 4_000, || true, || returned.notified()).await;

        assert_eq!(Instant::now(), returned_at);
        assert_eq!(start.elapsed(), Duration::from_millis(4));
    }

    #[tokio::test(start_paused = true)]
    async fn busy_discovery_observes_return_during_first_readiness_sample() {
        let start = Instant::now();
        let returned = Notify::new();
        let sampled = Cell::new(false);
        wait_for_discovery_retry(
            start + Duration::from_secs(1),
            || {
                if sampled.replace(true) {
                    true
                } else {
                    returned.notify_waiters();
                    false
                }
            },
            || returned.notified(),
        )
        .await;
        assert_eq!(
            Instant::now(),
            start,
            "the first return wakes the same slice"
        );
    }

    #[test]
    fn busy_discovery_retries_once_after_holder_return_or_ready_backoff()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            for notify in [true, false] {
                let returned = Notify::new();
                let ready = Cell::new(false);
                let attempts = Cell::new(0);
                let start = Instant::now();
                let backoff = Duration::from_micros(READ_RETRY_MICROS);
                let retry = async {
                    attempts.set(attempts.get() + 1);
                    wait_for_discovery_retry(
                        start + 5 * backoff,
                        || ready.get(),
                        || returned.notified(),
                    )
                    .await;
                    attempts.set(attempts.get() + 1);
                    Instant::now()
                };
                let release = async {
                    tokio::time::sleep_until(start + 3 * backoff + backoff / 2).await;
                    assert_eq!(attempts.get(), 1, "busy backoffs cannot issue new passes");
                    ready.set(true);
                    if notify {
                        returned.notify_waiters();
                    }
                };
                let (retried_at, ()) = tokio::join!(retry, release);
                assert_eq!(attempts.get(), 2);
                let expected = if notify {
                    3 * backoff + backoff / 2
                } else {
                    4 * backoff
                };
                assert!(
                    retried_at >= start + expected && retried_at < start + expected + backoff / 2
                );
            }
        });
        Ok(())
    }
}
