//! PREM-1b: the Premium pull schedule (PREMIUM-DELIVERY-0 §3, §3.1; §11 scope item 4).
//!
//! [`PremiumRefresher::admit`] starts, or wakes, one task per online account: it loads the
//! durable fence, pulls at once (fresh admission or reconnect), then pulls again
//! [`REFRESH_LEAD`] before each snapshot's `refresh_after`, never sooner than
//! [`MIN_REFRESH_INTERVAL`] after the last successful pull. Benefit ends at `refresh_after`
//! without newer evidence (Platform PREM-P §8.2, §8.5), so the lead leaves room for retries
//! before it. A failed pull is retried with capped exponential backoff and jitter; a 429 or 503
//! `Retry-After` is honoured within the cap. Each online account has one scheduled puller.
//! Registration is nonblocking. Until a pull
//! succeeds the account reads as not current. [`PremiumRefresher::release`] cancels the
//! schedule and drops the in-memory view.

use super::client::{PULL_TIMEOUT, PremiumSnapshotClient, PullFailure, fresh_nonce};
use super::{IngestOutcome, PremiumConsumer, PullTicket, diagnostics::SnapshotTrace};
use crate::durability::{DurabilityError, DurabilityRoot};
use oteryn_error_codes::{FieldValue, Level, Line, emit};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// The floor for scheduled and demand pulls after a successful pull (§12.2).
pub const MIN_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
/// How long before `refresh_after` the scheduled pull starts (PREM-P §8.5): several capped
/// retries fit in it.
pub const REFRESH_LEAD: Duration = Duration::from_secs(5 * 60);
pub const RETRY_BASE: Duration = Duration::from_secs(1);
/// The backoff cap, which also bounds an honoured `Retry-After`.
pub const RETRY_CAP: Duration = Duration::from_secs(60);
/// Give one pull a second of headroom for scheduling and fencing.
const DEMAND_TIMEOUT: Duration = PULL_TIMEOUT.saturating_add(Duration::from_secs(1));
/// Suppress repeated command-driven pulls within this interval after any attempt.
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

#[derive(Default)]
struct PullStatus {
    started_at: Option<Instant>,
    in_flight: bool,
    completed: Option<(PullTicket, Next)>,
}

struct Schedule {
    wake: Arc<Notify>,
    requested: watch::Sender<Option<PullTicket>>,
    status: watch::Receiver<PullStatus>,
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

    pub fn pulls_enabled(&self) -> bool {
        self.inner.client.is_some()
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
        let (results, status) = watch::channel(PullStatus::default());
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
                status,
                task,
            },
        );
    }

    /// Wait for the scheduled pull to fence its response. This does not issue
    /// a new pull, bypass backoff or reserve the durability holder.
    pub async fn wait_for_snapshot(&self, account: [u8; 16]) -> Result<(), &'static str> {
        if self.inner.client.is_none() {
            return Err("not_configured");
        }
        let mut status = self
            .schedules()
            .get(&account)
            .map(|schedule| schedule.status.clone())
            .ok_or("not_admitted")?;
        let snapshot = tokio::time::timeout(
            PULL_TIMEOUT + crate::durability::ROOT_RECOVERY_WINDOW,
            status.wait_for(|status| status.completed.is_some()),
        )
        .await
        .map_err(|_| "refresh_timeout")?
        .map_err(|_| "schedule_closed")?
        .completed;
        match snapshot.ok_or("schedule_closed")?.1 {
            Next::Refresh => Ok(()),
            Next::Retry(failure, ..) => Err(failure),
        }
    }

    /// Join the active pull or ask the existing account task for a new pull.
    /// The caller holds no transaction while waiting. Respect backoff and the attempt floor.
    /// A queued pull beyond the caller's wait budget will run in the background.
    pub async fn refresh_on_demand(&self, account: [u8; 16]) -> Result<(), &'static str> {
        if self.inner.client.is_none() {
            return Err("not_configured");
        }
        let (after, mut status) = {
            let schedules = self.schedules();
            let schedule = schedules.get(&account).ok_or("not_admitted")?;
            let latest = schedule.status.borrow();
            let after = if latest.in_flight {
                // The next completion from this worker is the pull already in progress.
                latest.completed.map(|(ticket, _)| ticket)
            } else {
                if matches!(latest.completed, Some((_, Next::Retry(..)))) {
                    return Err("backoff");
                }
                let since_start = latest.started_at.map(|at| at.elapsed());
                if since_start.is_some_and(|elapsed| elapsed < DEMAND_REFRESH_FLOOR) {
                    return Err("fresh_floor");
                }
                // Keep the status borrowed until the request is published. The worker
                // publishes its start before taking a ticket, so it can serve this demand.
                let after = self.consumer().ticket();
                schedule.requested.send_replace(Some(after));
                if since_start.is_some_and(|elapsed| {
                    MIN_REFRESH_INTERVAL.saturating_sub(elapsed) >= DEMAND_TIMEOUT
                }) {
                    return Err("fresh_floor");
                }
                Some(after)
            };
            (after, schedule.status.clone())
        };
        let observation = tokio::time::timeout(
            DEMAND_TIMEOUT,
            status.wait_for(|status| {
                status
                    .completed
                    .is_some_and(|(ticket, _)| after.is_none_or(|after| ticket > after))
            }),
        )
        .await
        .map_err(|_| "refresh_timeout")?
        .map_err(|_| "schedule_closed")?
        .completed;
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

    /// Whether an admitted account still has a task that can supply its first snapshot.
    pub fn has_schedule(&self, account_id: [u8; 16]) -> bool {
        self.schedules()
            .get(&account_id)
            .is_some_and(|schedule| !schedule.task.is_finished())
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
    results: watch::Sender<PullStatus>,
    heartbeat: oteryn_task_supervisor::Heartbeat,
) {
    let Some(client) = &inner.client else { return };
    // A load failure only delays the restrictive durable facts: the first pull fences against
    // the same durable rows and returns them.
    if let Err(error) = inner.consumer.load(&inner.root, account_id).await {
        SnapshotTrace::new(account_id).result("initial_fence_load_failed", Some(&error));
    }
    let mut attempt = 0;
    loop {
        heartbeat.beat();
        let started_at = Instant::now();
        results.send_modify(|status| {
            status.started_at = Some(started_at);
            status.in_flight = true;
        });
        let ticket = inner.consumer.ticket();
        let next = pull(&inner.consumer, &inner.root, client, account_id, ticket).await;
        let delay = match next {
            Next::Refresh => {
                attempt = 0;
                match (inner.consumer.refresh_after_us(account_id), now_us()) {
                    (Some(at), Some(now)) => after_success(at, now),
                    (Some(_), None) => {
                        SnapshotTrace::new(account_id).result("refresh_clock_unavailable", None);
                        MIN_REFRESH_INTERVAL
                    }
                    (None, _) => MIN_REFRESH_INTERVAL,
                }
            }
            Next::Retry(kind, status, retry_after) => {
                let delay = after_failure(attempt, retry_after, jitter());
                if status != 200 || kind == "content_type" || kind == "oversize" {
                    SnapshotTrace::new(account_id).result(kind, None);
                }
                let [a, b, c, d, ..] = account_id;
                let account = format!("{a:02x}{b:02x}{c:02x}{d:02x}");
                let retry_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX);
                emit(
                    "oteryn-game-server",
                    &Line::new(Level::Warn, "social", "premium_snapshot_pull_failed")
                        .field("pull_error", FieldValue::Token(kind))
                        .field("account", FieldValue::Owned(account))
                        .field("attempt", FieldValue::U64(u64::from(attempt)))
                        .field("status", FieldValue::U64(u64::from(status)))
                        .field("retry_ms", FieldValue::U64(retry_ms)),
                );
                attempt = attempt.saturating_add(1);
                delay
            }
        };
        results.send_modify(|status| {
            status.completed = Some((ticket, next));
            status.in_flight = false;
        });
        // Pending demands share the deadline from this pull's start.
        let _idle = heartbeat.expected_idle();
        let wait = async {
            tokio::select! {
                _ = wake.notified() => {}
                _ = async {
                    let _ = demands.wait_for(|requested| requested.is_some_and(|at| at > ticket)).await;
                    tokio::time::sleep_until(started_at + MIN_REFRESH_INTERVAL).await;
                }, if next == Next::Refresh => {}
            }
        };
        let _ = tokio::time::timeout(delay, wait).await;
    }
}

/// Refresh durable authority for an offline worker without changing session schedules.
pub async fn refresh_offline_snapshot(
    root: &DurabilityRoot,
    client: &PremiumSnapshotClient,
    account: [u8; 16],
) -> Result<(), DurabilityError> {
    let consumer = PremiumConsumer::default();
    let ticket = consumer.ticket();
    match pull(&consumer, root, client, account, ticket).await {
        Next::Refresh => Ok(()),
        Next::Retry(..) => Err(DurabilityError::Unavailable),
    }
}

async fn pull(
    consumer: &PremiumConsumer,
    root: &DurabilityRoot,
    client: &PremiumSnapshotClient,
    account_id: [u8; 16],
    ticket: PullTicket,
) -> Next {
    let Some(nonce) = fresh_nonce() else {
        consumer.pull_failed(account_id, ticket);
        return Next::Retry("nonce", 0, None);
    };
    let body = match client.pull(account_id, &nonce).await {
        Ok(body) => body,
        Err(failure) => {
            consumer.pull_failed(account_id, ticket);
            let (kind, status) = match failure {
                PullFailure::Transport => ("transport", 0),
                PullFailure::Timeout => ("timeout", 0),
                PullFailure::Status { status, .. } => {
                    let kind = match status {
                        400 => "http_400",
                        401 => "http_401",
                        403 => "http_403",
                        404 => "http_404",
                        429 => "http_429",
                        503 => "http_503",
                        _ => "http_status",
                    };
                    (kind, status)
                }
                PullFailure::ContentType => ("content_type", 200),
                PullFailure::Oversize => ("oversize", 200),
            };
            return Next::Retry(kind, status, failure.retry_after());
        }
    };
    match consumer
        .ingest_pull(root, account_id, ticket, &nonce, &body)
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

fn now_us() -> Option<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_micros()).ok())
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
