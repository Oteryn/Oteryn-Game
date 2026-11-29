//! PREM-1b: the Premium pull schedule (PREMIUM-DELIVERY-0 §3, §3.1; §11 scope item 4).
//!
//! [`PremiumRefresher::admit`] starts, or wakes, one task per online account: it loads the
//! durable fence, pulls at once (fresh admission or reconnect), then pulls again
//! [`REFRESH_LEAD`] before each snapshot's `refresh_after`, never sooner than
//! [`MIN_REFRESH_INTERVAL`] after the last successful pull. Benefit ends at `refresh_after`
//! without newer evidence (Platform PREM-P §8.2, §8.5), so the lead leaves room for retries
//! before it. A failed pull is retried with capped exponential backoff and jitter; a 429 or 503
//! `Retry-After` is honoured within the cap. The one task per account is the only puller, so
//! at most one request is in flight per account. Admission never waits on a pull: until one
//! succeeds the account reads as not current. [`PremiumRefresher::release`] cancels the
//! schedule and drops the in-memory view.

use super::client::{PULL_TIMEOUT, PremiumSnapshotClient, PullFailure, fresh_nonce};
use super::{IngestOutcome, PremiumConsumer, PullTicket, TrustedNow};
use crate::durability::DurabilityRoot;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

/// The floor between a successful pull and the next scheduled one (§10.2), so an authenticated
/// producer cannot drive a request loop.
pub const MIN_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
/// How long before `refresh_after` the scheduled pull starts (PREM-P §8.5): several capped
/// retries fit in it.
pub const REFRESH_LEAD: Duration = Duration::from_secs(5 * 60);
pub const RETRY_BASE: Duration = Duration::from_secs(1);
/// The backoff cap, which also bounds an honoured `Retry-After`.
pub const RETRY_CAP: Duration = Duration::from_secs(60);
/// Give one pull a second of headroom for scheduling and fencing.
const DEMAND_TIMEOUT: Duration = PULL_TIMEOUT.saturating_add(Duration::from_secs(1));
/// A recent snapshot already answers the gate. Suppress repeated pulls from denied invites.
const DEMAND_REFRESH_FLOOR: Duration = Duration::from_secs(30);

/// The delay after a successful pull: until [`REFRESH_LEAD`] before `refresh_after`, at least
/// [`MIN_REFRESH_INTERVAL`].
pub fn after_success(refresh_after_us: i64, now_us: i64) -> Duration {
    let lead_us = i64::try_from(REFRESH_LEAD.as_micros()).unwrap_or(i64::MAX);
    let until = u64::try_from(
        refresh_after_us
            .saturating_sub(lead_us)
            .saturating_sub(now_us),
    )
    .unwrap_or(0);
    Duration::from_micros(until).max(MIN_REFRESH_INTERVAL)
}

/// The delay before retry `attempt` (0 for the first) after a failed pull: exponential from
/// [`RETRY_BASE`], capped at [`RETRY_CAP`], with equal jitter (`jitter` in `[0, 1]`); a
/// `Retry-After` lengthens it up to the cap.
pub fn after_failure(attempt: u32, retry_after: Option<Duration>, jitter: f64) -> Duration {
    let ceiling = RETRY_BASE
        .saturating_mul(1 << attempt.min(16))
        .min(RETRY_CAP);
    let backoff = ceiling / 2 + (ceiling / 2).mul_f64(jitter.clamp(0.0, 1.0));
    retry_after.map_or(backoff, |wait| backoff.max(wait.min(RETRY_CAP)))
}

/// What one pull leaves the schedule to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    /// The pull succeeded or ended in a durable denial: refresh on schedule.
    Refresh,
    /// The pull failed: retry with backoff.
    Retry(&'static str, u16, Option<Duration>),
}

struct Schedule {
    wake: Arc<Notify>,
    requested: watch::Sender<Option<PullTicket>>,
    completed: watch::Receiver<Option<(PullTicket, Next)>>,
    task: JoinHandle<()>,
}

struct Inner {
    consumer: Arc<PremiumConsumer>,
    root: DurabilityRoot,
    client: Option<PremiumSnapshotClient>,
}

/// The scheduled tasks. Owned by the refresher handles only, never by a task, so dropping the
/// last handle (a node shutdown) aborts every task.
#[derive(Default)]
struct Schedules(Mutex<HashMap<[u8; 16], Schedule>>);

impl Drop for Schedules {
    fn drop(&mut self) {
        let schedules = self.0.get_mut().unwrap_or_else(PoisonError::into_inner);
        for (_, schedule) in schedules.drain() {
            schedule.task.abort();
        }
    }
}

/// The Premium pulls of one node. Without a client (no configuration) nothing is pulled and
/// every account reads Free. Dropping the last handle cancels every schedule.
#[derive(Clone)]
pub struct PremiumRefresher {
    inner: Arc<Inner>,
    schedules: Arc<Schedules>,
}

impl PremiumRefresher {
    pub fn new(
        consumer: Arc<PremiumConsumer>,
        root: DurabilityRoot,
        client: Option<PremiumSnapshotClient>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                consumer,
                root,
                client,
            }),
            schedules: Arc::default(),
        }
    }

    pub fn consumer(&self) -> &PremiumConsumer {
        &self.inner.consumer
    }

    /// Fresh admission or reconnect of `account_id`: pull before any Premium read. Returns at
    /// once; must run inside the Tokio runtime.
    pub fn admit(&self, account_id: [u8; 16]) {
        self.inner.consumer.profile_b_admit(account_id);
        if self.inner.client.is_none() {
            return;
        }
        let mut schedules = self.schedules();
        if let Some(schedule) = schedules.get(&account_id)
            && !schedule.task.is_finished()
        {
            // Pull now; a pull in flight is followed by exactly one more.
            schedule.wake.notify_one();
            return;
        }
        let wake = Arc::new(Notify::new());
        self.inner
            .consumer
            .profile_b_register_wake(account_id, &wake);
        let task_wake = wake.clone();
        let (requested, demands) = watch::channel(None);
        let (results, completed) = watch::channel(None);
        let inner = self.inner.clone();
        let task = oteryn_task_supervisor::spawn_supervised_with_heartbeat(
            "premium_refresh",
            None,
            move |heartbeat| run(inner, account_id, task_wake, demands, results, heartbeat),
        );
        schedules.insert(
            account_id,
            Schedule {
                wake,
                requested,
                completed,
                task,
            },
        );
    }

    /// Ask the existing account task for evidence from a pull started after this request.
    /// The caller holds no transaction while waiting. Skip backoff and recently issued evidence.
    pub async fn refresh_on_demand(
        &self,
        account: [u8; 16],
        now: Option<TrustedNow>,
    ) -> Result<(), &'static str> {
        if self.inner.client.is_none() {
            return Err("not_configured");
        }
        let (after, mut completed) = {
            let schedules = self.schedules();
            let schedule = schedules.get(&account).ok_or("not_admitted")?;
            let consumer = self.consumer();
            let latest = *schedule.completed.borrow();
            match latest {
                Some((_, Next::Retry(..))) => return Err("backoff"),
                Some((_, Next::Refresh))
                    if now.is_some()
                        && consumer.refresh_after_us(account).is_some()
                        && Duration::from_millis(consumer.snapshot_diagnostics(account, now).1)
                            < DEMAND_REFRESH_FLOOR =>
                {
                    return Err("fresh_floor");
                }
                _ => {}
            }
            let after = consumer.ticket();
            schedule.requested.send_replace(Some(after));
            (after, schedule.completed.clone())
        };
        let observation = *tokio::time::timeout(
            DEMAND_TIMEOUT,
            completed.wait_for(|result| result.is_some_and(|(ticket, _)| ticket > after)),
        )
        .await
        .map_err(|_| "refresh_timeout")?
        .map_err(|_| "schedule_closed")?;
        match observation.ok_or("schedule_closed")?.1 {
            Next::Refresh => Ok(()),
            Next::Retry(failure, ..) => Err(failure),
        }
    }

    /// The account has no session left on this node: cancel its schedule and drop its view.
    pub fn release(&self, account_id: [u8; 16]) {
        self.inner.consumer.profile_b_release(account_id);
        if let Some(schedule) = self.schedules().remove(&account_id) {
            schedule.task.abort();
        }
        self.inner.consumer.release(account_id);
    }

    fn schedules(&self) -> std::sync::MutexGuard<'_, HashMap<[u8; 16], Schedule>> {
        self.schedules
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

async fn run(
    inner: Arc<Inner>,
    account_id: [u8; 16],
    wake: Arc<Notify>,
    mut demands: watch::Receiver<Option<PullTicket>>,
    results: watch::Sender<Option<(PullTicket, Next)>>,
    heartbeat: oteryn_task_supervisor::Heartbeat,
) {
    let Some(client) = &inner.client else { return };
    // A load failure only delays the restrictive durable facts: the first pull fences against
    // the same durable rows and returns them.
    let _ = inner.consumer.load(&inner.root, account_id).await;
    let mut attempt = 0;
    loop {
        heartbeat.beat();
        let ticket = inner.consumer.ticket();
        let next = pull(&inner, client, account_id, ticket).await;
        let delay = match next {
            Next::Refresh => {
                attempt = 0;
                let refresh_after = inner.consumer.refresh_after_us(account_id);
                refresh_after.map_or(MIN_REFRESH_INTERVAL, |at| after_success(at, now_us()))
            }
            Next::Retry(kind, status, retry_after) => {
                let delay = after_failure(attempt, retry_after, jitter());
                log_retry(account_id, kind, status, attempt, delay);
                attempt = attempt.saturating_add(1);
                delay
            }
        };
        results.send_replace(Some((ticket, next)));
        // Reconnects and hints keep their existing wake path. Pace command wakes on a
        // successful schedule.
        let _idle = heartbeat.expected_idle();
        let wait = async {
            tokio::select! {
                _ = wake.notified() => {}
                _ = async {
                    let _ = demands.wait_for(|requested| requested.is_some_and(|at| at > ticket)).await;
                    tokio::time::sleep(RETRY_BASE).await;
                }, if next == Next::Refresh => {}
            }
        };
        let _ = tokio::time::timeout(delay, wait).await;
    }
}

async fn pull(
    inner: &Inner,
    client: &PremiumSnapshotClient,
    account_id: [u8; 16],
    ticket: PullTicket,
) -> Next {
    // A failure to obtain a snapshot leaves accepted evidence usable through its existing window.
    let Some(nonce) = fresh_nonce() else {
        return Next::Retry("nonce", 0, None);
    };
    let body = match client.pull(account_id, &nonce).await {
        Ok(body) => body,
        Err(failure) => {
            let kind = match failure {
                PullFailure::Transport => "transport",
                PullFailure::Timeout => "timeout",
                PullFailure::Status { status: 400, .. } => "http_400",
                PullFailure::Status { status: 401, .. } => "http_401",
                PullFailure::Status { status: 403, .. } => "http_403",
                PullFailure::Status { status: 404, .. } => "http_404",
                PullFailure::Status { status: 429, .. } => "http_429",
                PullFailure::Status { status: 503, .. } => "http_503",
                PullFailure::Status { .. } => "http_status",
                PullFailure::ContentType => "content_type",
                PullFailure::Oversize => "oversize",
            };
            let status = match failure {
                PullFailure::Status { status, .. } => status,
                PullFailure::ContentType | PullFailure::Oversize => 200,
                PullFailure::Transport | PullFailure::Timeout => 0,
            };
            return Next::Retry(kind, status, failure.retry_after());
        }
    };
    match inner
        .consumer
        .ingest_pull(&inner.root, account_id, ticket, &nonce, &body)
        .await
    {
        IngestOutcome::Accepted
        | IngestOutcome::Replayed
        | IngestOutcome::Conflict
        | IngestOutcome::Rejected(super::snapshot::SnapshotRejection::Unsupported) => Next::Refresh,
        IngestOutcome::Stale => Next::Retry("stale_response", 200, None),
        IngestOutcome::Rejected(super::snapshot::SnapshotRejection::Malformed) => {
            Next::Retry("malformed", 200, None)
        }
        IngestOutcome::FenceUnavailable => Next::Retry("fence_unavailable", 200, None),
    }
}

fn log_retry(account: [u8; 16], kind: &'static str, status: u16, attempt: u32, delay: Duration) {
    use oteryn_error_codes::{FieldValue, Level, Line, emit};
    let [a, b, c, d, ..] = account;
    emit(
        "oteryn-game-server",
        &Line::new(Level::Warn, "social", "premium_snapshot_pull_failed")
            .field("pull_error", FieldValue::Token(kind))
            .field(
                "account",
                FieldValue::Owned(format!("{a:02x}{b:02x}{c:02x}{d:02x}")),
            )
            .field("attempt", FieldValue::U64(u64::from(attempt)))
            .field("status", FieldValue::U64(u64::from(status)))
            .field(
                "retry_ms",
                FieldValue::U64(u64::try_from(delay.as_millis()).unwrap_or(u64::MAX)),
            ),
    );
}

fn now_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_micros()).ok())
        .unwrap_or(0)
}

pub(crate) fn jitter() -> f64 {
    let mut byte = [0u8; 2];
    let filled = rustls::crypto::aws_lc_rs::default_provider()
        .secure_random
        .fill(&mut byte)
        .is_ok();
    if filled {
        f64::from(u16::from_be_bytes(byte)) / f64::from(u16::MAX)
    } else {
        0.5
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        PremiumClass,
        client::PremiumClientConfig,
        snapshot::{canonical_uuid, validate},
        test_producer::{ProducerRequest, Reply, TestPki, TestProducer, snapshot},
    };
    use super::*;

    #[tokio::test]
    async fn premium_http_failure_keeps_current_proof() -> Result<(), Box<dyn std::error::Error>> {
        let account = [0xab; 16];
        let now = TrustedNow::new(1_790_769_660_000_000, 0);
        let request = ProducerRequest {
            account_id: canonical_uuid(account),
            nonce: fresh_nonce().ok_or("nonce unavailable")?,
        };
        let evidence = validate(&snapshot(&request, 7, &[]), account, &request.nonce)
            .map_err(|_| "invalid fixture evidence")?;
        let consumer = Arc::new(PremiumConsumer::default());
        consumer.prove_for_test(evidence);
        let pki = TestPki::new();
        let producer = TestProducer::start(&pki, |_| Reply::status(503)).await;
        let client = PremiumSnapshotClient::new(&PremiumClientConfig {
            origin: producer.origin.clone(),
            identity_pem: pki.client_identity_pem.into_bytes(),
            platform_ca_pem: pki.ca_pem.into_bytes(),
        })?;
        let inner = Inner {
            consumer: consumer.clone(),
            root: DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")?,
            client: None,
        };

        assert_eq!(consumer.class(account, now), PremiumClass::CurrentAuthority);
        assert_eq!(
            pull(&inner, &client, account, consumer.ticket()).await,
            Next::Retry("http_503", 503, None)
        );
        assert_eq!(consumer.class(account, now), PremiumClass::CurrentAuthority);
        Ok(())
    }
}
