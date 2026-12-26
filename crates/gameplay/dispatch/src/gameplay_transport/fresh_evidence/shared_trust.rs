//! One read of the fresh signing trust for all logins of a node (owner decision 2026-12-22).
//!
//! The trust belongs to the key, not to the login. A login uses the last accepted read while it
//! is younger than [`REUSE_AGE`]; after that one login reads and the others wait for its result.
//! There is no periodic read: a node without logins asks Platform nothing.
//!
//! A shared read never extends the five-second source age. The composition and the commit check
//! the age of the stored observation themselves, so a login that comes too late is stale there.

#[cfg(test)]
use super::EvidenceUnavailable;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
use tokio::time::Instant;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::shared_trust::{
    MAX_KEYS, REUSE_AGE,
};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::shared_trust::SharedTrust;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use std::future::Future;

    const REFUSED: EvidenceUnavailable = EvidenceUnavailable::new("response", "unavailable");

    fn run(test: impl Future<Output = ()>) -> std::io::Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()?
            .block_on(test);
        Ok(())
    }

    /// One login: its read takes 100 ms and is counted.
    async fn login(
        trust: &SharedTrust,
        key: &str,
        reads: &AtomicUsize,
        outcome: Result<(), EvidenceUnavailable>,
    ) -> Result<(), EvidenceUnavailable> {
        trust
            .read_once(key, async || {
                reads.fetch_add(1, Ordering::Relaxed);
                tokio::time::sleep(Duration::from_millis(100)).await;
                outcome.map(|()| Some([7; 32]))
            })
            .await
    }

    #[test]
    fn two_hundred_logins_at_once_read_the_trust_once() -> std::io::Result<()> {
        run(async {
            let trust = Arc::new(SharedTrust::default());
            let reads = Arc::new(AtomicUsize::new(0));
            let started = Instant::now();
            let mut logins = tokio::task::JoinSet::new();
            for _ in 0..200 {
                let (trust, reads) = (Arc::clone(&trust), Arc::clone(&reads));
                logins.spawn(async move { login(&trust, "key", &reads, Ok(())).await });
            }
            while let Some(done) = logins.join_next().await {
                assert!(matches!(done, Ok(Ok(()))));
            }
            assert_eq!(reads.load(Ordering::Relaxed), 1);
            assert_eq!(started.elapsed(), Duration::from_millis(100));
        })
    }

    #[test]
    fn an_accepted_read_is_used_only_while_it_is_young() -> std::io::Result<()> {
        run(async {
            let (trust, reads) = (SharedTrust::default(), AtomicUsize::new(0));
            assert_eq!(login(&trust, "key", &reads, Ok(())).await, Ok(()));
            // The age counts from the start of the exchange, which took 100 ms.
            tokio::time::sleep(REUSE_AGE - Duration::from_millis(101)).await;
            assert_eq!(login(&trust, "key", &reads, Err(REFUSED)).await, Ok(()));
            assert_eq!(reads.load(Ordering::Relaxed), 1);
            tokio::time::sleep(Duration::from_millis(1)).await;
            assert_eq!(login(&trust, "key", &reads, Ok(())).await, Ok(()));
            assert_eq!(reads.load(Ordering::Relaxed), 2);
        })
    }

    #[test]
    fn the_key_of_a_young_accepted_read_is_known_without_a_read() -> std::io::Result<()> {
        run(async {
            let (trust, reads) = (SharedTrust::default(), AtomicUsize::new(0));
            assert_eq!(trust.young_key("key"), None);
            assert_eq!(login(&trust, "key", &reads, Ok(())).await, Ok(()));
            assert_eq!(trust.young_key("key"), Some([7; 32]));
            assert_eq!(trust.young_key("other"), None);
            tokio::time::sleep(REUSE_AGE).await;
            assert_eq!(trust.young_key("key"), None);
            assert_eq!(
                login(&trust, "key", &reads, Err(REFUSED)).await,
                Err(REFUSED)
            );
            assert_eq!(trust.young_key("key"), None);
            // A key Platform does not trust has an answer and no public key.
            assert_eq!(
                trust.read_once("untrusted", async || Ok(None)).await,
                Ok(())
            );
            assert_eq!(trust.young_key("untrusted"), None);
            assert_eq!(reads.load(Ordering::Relaxed), 2);
        })
    }

    #[test]
    fn a_refused_read_answers_those_who_waited_and_nobody_later() -> std::io::Result<()> {
        run(async {
            let (trust, reads) = (SharedTrust::default(), AtomicUsize::new(0));
            let (first, second) = tokio::join!(
                login(&trust, "key", &reads, Err(REFUSED)),
                login(&trust, "key", &reads, Ok(())),
            );
            assert_eq!((first, second), (Err(REFUSED), Err(REFUSED)));
            assert_eq!(reads.load(Ordering::Relaxed), 1);
            tokio::time::sleep(Duration::from_millis(1)).await;
            assert_eq!(login(&trust, "key", &reads, Ok(())).await, Ok(()));
            assert_eq!(reads.load(Ordering::Relaxed), 2);
        })
    }

    #[test]
    fn a_cancelled_reader_hands_the_read_to_the_next_login() -> std::io::Result<()> {
        run(async {
            let (trust, reads) = (SharedTrust::default(), AtomicUsize::new(0));
            let (cancelled, next) = tokio::join!(
                tokio::time::timeout(
                    Duration::from_millis(50),
                    login(&trust, "key", &reads, Ok(())),
                ),
                login(&trust, "key", &reads, Ok(())),
            );
            assert!(cancelled.is_err());
            assert_eq!(next, Ok(()));
            assert_eq!(reads.load(Ordering::Relaxed), 2);
        })
    }

    #[test]
    fn each_key_has_its_own_read_and_unknown_keys_cannot_pile_up() -> std::io::Result<()> {
        run(async {
            let (trust, reads) = (SharedTrust::default(), AtomicUsize::new(0));
            assert_eq!(login(&trust, "key", &reads, Ok(())).await, Ok(()));
            for unknown in 0..3 * MAX_KEYS {
                let unknown = format!("unknown-{unknown}");
                assert_eq!(
                    trust.read_once(&unknown, async || Err(REFUSED)).await,
                    Err(REFUSED)
                );
            }
            let kept = trust.keys.lock().map(|keys| keys.len()).unwrap_or(0);
            assert!((1..=MAX_KEYS).contains(&kept), "{kept}");
            // The key of the real logins was young all the time and stayed.
            assert_eq!(login(&trust, "key", &reads, Ok(())).await, Ok(()));
            assert_eq!(reads.load(Ordering::Relaxed), 1);
        })
    }
}
