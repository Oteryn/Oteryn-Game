//! Core part of `gameplay_transport::fresh_evidence::shared_trust`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::EvidenceUnavailable;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::time::Instant;

/// How long an accepted read is used by later logins, counted from the start of its exchange.
pub const REUSE_AGE: Duration = Duration::from_secs(2);

/// NSRC-EXCHANGE and NSRC-PUBLISH of the read that is waited for.
const SHARE_WAIT: Duration = Duration::from_secs(5);

/// The key id is not authenticated yet, so the number of remembered keys has a bound.
pub const MAX_KEYS: usize = 64;

/// Logins that wait for a shared read at one time.
const MAX_WAITING: usize = 200;

/// The public key of a trusted key id, `None` when Platform does not trust it.
pub type TrustedKey = Option<[u8; 32]>;

#[derive(Clone, Copy)]
pub struct Read {
    pub started: Instant,
    ended: Instant,
    pub outcome: Result<TrustedKey, EvidenceUnavailable>,
}

impl Read {
    /// A result that ended after the login asked is the answer to its demand, a refusal too.
    /// Otherwise only an accepted read counts, and only while it is young.
    fn answers(&self, asked: Instant) -> bool {
        self.ended > asked
            || (self.outcome.is_ok() && asked.duration_since(self.started) < REUSE_AGE)
    }
}

pub type Key = tokio::sync::Mutex<Option<Read>>;

#[derive(Default)]
pub struct SharedTrust {
    pub keys: Mutex<BTreeMap<String, Arc<Key>>>,
    waiting: AtomicUsize,
}

pub struct Waiting<'a>(&'a AtomicUsize);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl SharedTrust {
    /// Returns the result of a read that is young enough, or runs `read` for all who wait.
    ///
    /// A login that is cancelled while it reads leaves no result, and the next one reads.
    pub async fn read_once(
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
    pub fn young_key(&self, key_id: &str) -> TrustedKey {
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

    pub fn key(&self, key_id: &str, now: Instant) -> Result<Arc<Key>, EvidenceUnavailable> {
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
