//! One read of the fresh signing trust for all logins of a node (owner decision 2026-12-22).
//!
//! The trust belongs to the key, not to the login. A login uses the last accepted read while it
//! is younger than [`REUSE_AGE`]; after that one login reads and the others wait for its result.
//! There is no periodic read: a node without logins asks Platform nothing.
//!
//! A shared read never extends the five-second source age. The composition and the commit check
//! the age of the stored observation themselves, so a login that comes too late is stale there.

use super::EvidenceUnavailable;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::time::Instant;

/// How long an accepted read is used by later logins, counted from the start of its exchange.
const REUSE_AGE: Duration = Duration::from_secs(2);
/// NSRC-EXCHANGE and NSRC-PUBLISH of the read that is waited for.
const SHARE_WAIT: Duration = Duration::from_secs(5);
/// The key id is not authenticated yet, so the number of remembered keys has a bound.
const MAX_KEYS: usize = 64;
/// Logins that wait for a shared read at one time.
const MAX_WAITING: usize = 200;

/// The public key of a trusted key id, `None` when Platform does not trust it.
pub(super) type TrustedKey = Option<[u8; 32]>;

#[derive(Clone, Copy)]
struct Read {
    started: Instant,
    ended: Instant,
    outcome: Result<TrustedKey, EvidenceUnavailable>,
}

impl Read {
    /// A result that ended after the login asked is the answer to its demand, a refusal too.
    /// Otherwise only an accepted read counts, and only while it is young.
    fn answers(&self, asked: Instant) -> bool {
        self.ended > asked
            || (self.outcome.is_ok() && asked.duration_since(self.started) < REUSE_AGE)
    }
}

type Key = tokio::sync::Mutex<Option<Read>>;

#[derive(Default)]
pub(super) struct SharedTrust {
    keys: Mutex<BTreeMap<String, Arc<Key>>>,
    waiting: AtomicUsize,
}

struct Waiting<'a>(&'a AtomicUsize);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl SharedTrust {
    /// Returns the result of a read that is young enough, or runs `read` for all who wait.
    ///
    /// A login that is cancelled while it reads leaves no result, and the next one reads.
    pub(super) async fn read_once(
        &self,
        key_id: &str,
        read: impl AsyncFnOnce() -> Result<TrustedKey, EvidenceUnavailable>,
    ) -> Result<(), EvidenceUnavailable> {
        let asked = Instant::now();
        let key = self.key(key_id, asked)?;
        let waiting = self.wait()?;
        let mut last = tokio::time::timeout(SHARE_WAIT, key.lock())
            .await
            .map_err(|_| EvidenceUnavailable::new("trust", "share_wait"))?;
        drop(waiting);
        if let Some(read) = last.filter(|read| read.answers(asked)) {
            return read.outcome.map(|_| ());
        }
        let started = Instant::now();
        let outcome = read().await;
        *last = Some(Read {
            started,
            ended: Instant::now(),
            outcome,
        });
        outcome.map(|_| ())
    }

    /// The public key of `key_id` if the last accepted read is still young and says that the key
    /// is trusted. It never reads and never waits, so during a new read there is no answer.
    pub(super) fn young_key(&self, key_id: &str) -> TrustedKey {
        let key = {
            let keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(keys.get(key_id)?)
        };
        let last = (*key.try_lock().ok()?)?;
        last.answers(Instant::now())
            .then_some(last.outcome.ok()?)
            .flatten()
    }

    fn wait(&self) -> Result<Waiting<'_>, EvidenceUnavailable> {
        self.waiting
            .try_update(Ordering::AcqRel, Ordering::Acquire, |waiting| {
                (waiting < MAX_WAITING).then_some(waiting + 1)
            })
            .map_err(|_| EvidenceUnavailable::new("trust", "queue_full"))?;
        Ok(Waiting(&self.waiting))
    }

    fn key(&self, key_id: &str, now: Instant) -> Result<Arc<Key>, EvidenceUnavailable> {
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(key) = keys.get(key_id) {
            return Ok(Arc::clone(key));
        }
        if keys.len() >= MAX_KEYS {
            // Only a key somebody uses now, or whose read is still young, is kept.
            keys.retain(|_, key| {
                Arc::strong_count(key) > 1
                    || key
                        .try_lock()
                        .is_ok_and(|last| last.is_some_and(|read| read.answers(now)))
            });
        }
        if keys.len() >= MAX_KEYS {
            return Err(EvidenceUnavailable::new("trust", "too_many_keys"));
        }
        let key = Arc::default();
        keys.insert(key_id.to_owned(), Arc::clone(&key));
        Ok(key)
    }
}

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
