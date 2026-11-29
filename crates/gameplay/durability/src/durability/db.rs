use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::{DurabilityError, SchemaCompatibility, schema};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sqlx::pool::{PoolConnection, PoolConnectionReturnDisposition};
use sqlx::postgres::{
    BudgetError, PgAuthenticationPolicy, PgConnectOptions, PgPoolOptions, PgSslMode, Postgres,
    ResourceBudget,
};
use sqlx::{Acquire, PgPool, Transaction};
use std::fmt::{self, Write as _};
use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Notify};
use tokio::time::Instant as TokioInstant;

mod foreground;
mod holder_queue;
#[cfg(any(test, feature = "test-support"))]
mod quest_clock;
mod ready_admission;

use foreground::HolderPriority;
pub use holder_queue::HolderWaiter;
use holder_queue::{HolderQueue, Turn};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const DB_TRANSACTION_FAILED: oteryn_error_codes::ErrorCode = oteryn_error_codes::ErrorCode::new(
    3012,
    "DURABILITY_TRANSACTION_FAILED",
    oteryn_error_codes::Category::InternalUnavailable,
    oteryn_error_codes::Progression::Retryable,
);
const DB_PASS_DEADLINE_MILLIS: u64 = 2_000;
pub const DB_PASS_DEADLINE: Duration = Duration::from_millis(DB_PASS_DEADLINE_MILLIS);
pub const ROOT_RECOVERY_WINDOW: Duration = Duration::from_secs(5);
const HOLDER_IDLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const HOLDER_MAX_LIFETIME: Duration = Duration::from_secs(30 * 60);
// Two durability connections per node: one shared holder and one retained-receipt publisher.
// The separately configured CHAT-2B relay can open up to four chat connections.
const ROOT_HOLDER_CONNECTIONS: u32 = 1;
const RETAINED_RECEIPT_PUBLISHER_CONNECTIONS: u32 = 1;
/// Fallback for SQLx idle-pool maintenance and expiry of abandoned FIFO tickets.
const HOLDER_RETURN_POLL: Duration = Duration::from_millis(10);
/// A semantic pass that keeps the single holder at least this long is reported on stderr
/// (NBDIAG-3): every other owner's non-blocking checkout fails meanwhile.
const SLOW_PASS_REPORT: Duration = Duration::from_millis(1_000);

/// The current checkout site, with its issue time, semantic deadline when applicable,
/// and connection trace.
type HolderOwner = Option<(
    &'static std::panic::Location<'static>,
    Instant,
    Option<TokioInstant>,
    Option<[u8; 16]>,
)>;

/// A source location that took or asked for the holder.
type Site = &'static std::panic::Location<'static>;

tokio::task_local! {
    /// The connection trace of the task issuing semantic passes, when a connection set one
    /// (LOGDBG-C). Diagnostics only: nothing decides on it.
    static HOLDER_TRACE: [u8; 16];
    // The outer option records a refusal even if no owner was available.
    static REFUSED_CHECKOUT_OWNER: std::cell::Cell<Option<Option<Site>>>;
}

/// Runs `future` with `trace` as the connection trace of the semantic passes it issues, and of
/// the root tasks it spawns (LOGDBG-C).
pub async fn with_holder_trace<F: Future>(trace: [u8; 16], future: F) -> F::Output {
    HOLDER_TRACE.scope(trace, future).await
}

/// Capture the owner observed at a refused checkout in this attempt, for diagnostics.
pub async fn observe_refused_checkout<F: Future>(future: F) -> (F::Output, Option<Option<Site>>) {
    REFUSED_CHECKOUT_OWNER
        .scope(std::cell::Cell::new(None), async {
            let result = future.await;
            (result, REFUSED_CHECKOUT_OWNER.with(std::cell::Cell::get))
        })
        .await
}

fn holder_trace() -> Option<[u8; 16]> {
    HOLDER_TRACE.try_with(|trace| *trace).ok()
}

/// The same text as the transport's connection trace, so holder and transport lines join.
fn format_trace(trace: [u8; 16]) -> String {
    let mut text = String::with_capacity(36);
    for (index, byte) in trace.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn site_text(site: Option<Site>) -> String {
    site.map_or_else(|| "none".to_owned(), ToString::to_string)
}

/// Adds one to `owner`'s count.
fn tally(counts: &mut Vec<(Option<Site>, u64)>, owner: Option<Site>) {
    let same = |known: &Option<Site>| match (known, owner) {
        (Some(known), Some(owner)) => std::ptr::eq(*known, owner),
        (None, None) => true,
        _ => false,
    };
    match counts.iter_mut().find(|(known, _)| same(known)) {
        Some((_, count)) => *count += 1,
        None => counts.push((owner, 1)),
    }
}

/// The owner counted most often; `None` when nothing was counted.
fn dominant(counts: &[(Option<Site>, u64)]) -> Option<Option<Site>> {
    counts
        .iter()
        .max_by_key(|(_, count)| *count)
        .map(|(owner, _)| *owner)
}

/// A waiter that waited at least this long for the holder is reported when it gets it.
const HOLDER_WAIT_REPORT: Duration = Duration::from_millis(500);
/// A waiter refused longer ago than this gave up; its next checkout starts a new wait.
const HOLDER_WAIT_STALE: Duration = ROOT_RECOVERY_WINDOW;

/// One call site's refused checkouts since its last successful one (LOGDBG-C).
struct PendingWait {
    waiter: Site,
    first: Instant,
    last: Instant,
    attempts: u64,
    owners: Vec<(Option<Site>, u64)>,
}

static HOLDER_WAITS: StdMutex<Vec<PendingWait>> = StdMutex::new(Vec::new());

/// Counts a refused checkout of `waiter` while `owner` held the holder.
fn note_wait_refused(
    waits: &mut Vec<PendingWait>,
    waiter: Site,
    owner: Option<Site>,
    now: Instant,
) {
    let index = waits
        .iter()
        .position(|wait| std::ptr::eq(wait.waiter, waiter))
        .unwrap_or_else(|| {
            waits.push(PendingWait {
                waiter,
                first: now,
                last: now,
                attempts: 0,
                owners: Vec::new(),
            });
            waits.len() - 1
        });
    if let Some(wait) = waits.get_mut(index) {
        if now.duration_since(wait.last) > HOLDER_WAIT_STALE {
            wait.first = now;
            wait.attempts = 0;
            wait.owners.clear();
        }
        wait.last = now;
        wait.attempts += 1;
        tally(&mut wait.owners, owner);
    }
}

/// Ends `waiter`'s wait at its checkout `now`; the wait when it is worth reporting.
fn finish_wait(waits: &mut Vec<PendingWait>, waiter: Site, now: Instant) -> Option<PendingWait> {
    let index = waits
        .iter()
        .position(|wait| std::ptr::eq(wait.waiter, waiter))?;
    let wait = waits.swap_remove(index);
    (now.duration_since(wait.last) <= HOLDER_WAIT_STALE
        && now.duration_since(wait.first) >= HOLDER_WAIT_REPORT)
        .then_some(wait)
}

fn holder_wait_line(wait: &PendingWait, waited: Duration) -> oteryn_error_codes::Line<'static> {
    oteryn_error_codes::Line::new(oteryn_error_codes::Level::Warn, "durability", "holder_wait")
        .field(
            "waiter",
            oteryn_error_codes::FieldValue::Owned(wait.waiter.to_string()),
        )
        .field("waited_ms", millis(waited))
        .field(
            "attempts",
            oteryn_error_codes::FieldValue::U64(wait.attempts),
        )
        .field(
            "dominant_owner",
            oteryn_error_codes::FieldValue::Owned(site_text(dominant(&wait.owners).flatten())),
        )
}

fn pass_slow_line(
    caller: Site,
    held: Duration,
    deadline_exceeded: bool,
) -> oteryn_error_codes::Line<'static> {
    oteryn_error_codes::Line::new(oteryn_error_codes::Level::Warn, "durability", "pass_slow")
        .field(
            "caller",
            oteryn_error_codes::FieldValue::Owned(caller.to_string()),
        )
        .field("held_ms", millis(held))
        .field(
            "deadline_exceeded",
            oteryn_error_codes::FieldValue::Token(if deadline_exceeded { "true" } else { "false" }),
        )
}

/// `owner`: the pass holding the holder and for how long; `None` when no pass owns it.
fn holder_stuck_line(owner: Option<(Site, Duration)>) -> oteryn_error_codes::Line<'static> {
    let line = oteryn_error_codes::Line::new(
        oteryn_error_codes::Level::Warn,
        "durability",
        "holder_stuck",
    )
    .field(
        "caller",
        oteryn_error_codes::FieldValue::Owned(site_text(owner.map(|(caller, _)| caller))),
    );
    match owner {
        Some((_, held)) => line.field("held_ms", millis(held)),
        None => line,
    }
}

/// Records a refused checkout of `waiter` against the pass that holds the holder (LOGDBG-C).
fn record_refused_checkout(slot: &StdMutex<HolderOwner>, waiter: Site) {
    let owner = slot
        .lock()
        .ok()
        .and_then(|owner| owner.map(|(site, ..)| site));
    let _ = REFUSED_CHECKOUT_OWNER.try_with(|observed| observed.set(Some(owner)));
    record_holder_use(Some(waiter), None, Some(owner));
    if let Ok(mut waits) = HOLDER_WAITS.lock() {
        note_wait_refused(&mut waits, waiter, owner, Instant::now());
    }
}

/// Reports `waiter`'s wait, if long enough, now that it has the holder (LOGDBG-C).
fn record_checkout(waiter: Site, now: Instant, trace: Option<[u8; 16]>) {
    let Some(wait) = HOLDER_WAITS
        .lock()
        .ok()
        .and_then(|mut waits| finish_wait(&mut waits, waiter, now))
    else {
        return;
    };
    let trace = trace.map(format_trace);
    let mut line = holder_wait_line(&wait, now.duration_since(wait.first));
    if let Some(trace) = trace.as_deref() {
        line = line.trace(trace);
    }
    oteryn_error_codes::emit(DIAGNOSTIC_PROCESS, &line);
}

/// How long a holder usage report covers (NBDIAG-5).
const HOLDER_USAGE_WINDOW: Duration = Duration::from_secs(10);

/// One call site's use of the single holder within a usage window (NBDIAG-5). `None` as the
/// call site is the readiness maintenance window.
#[derive(Default)]
struct CallerUsage {
    passes: u64,
    held: Duration,
    refused: u64,
    /// The pass that held the holder at each refused checkout (LOGDBG-C).
    refused_by: Vec<(Option<Site>, u64)>,
}

struct HolderUsage {
    since: Instant,
    callers: Vec<(Option<&'static std::panic::Location<'static>>, CallerUsage)>,
}

static HOLDER_USAGE: StdMutex<Option<HolderUsage>> = StdMutex::new(None);

/// Adds one checkout (`Some` held time) or one refused checkout (`None`) to the usage window
/// and reports the window on stderr once it is complete (NBDIAG-5).
fn record_holder_usage(
    caller: Option<&'static std::panic::Location<'static>>,
    held: Option<Duration>,
) {
    record_holder_use(caller, held, None);
}

/// [`record_holder_usage`]; a refused checkout also counts `refused_by`, the pass that held the
/// holder, when it was observed.
fn record_holder_use(
    caller: Option<Site>,
    held: Option<Duration>,
    refused_by: Option<Option<Site>>,
) {
    let Ok(mut usage) = HOLDER_USAGE.lock() else {
        return;
    };
    let now = Instant::now();
    let window = usage.get_or_insert_with(|| HolderUsage {
        since: now,
        callers: Vec::new(),
    });
    let position = window
        .callers
        .iter()
        .position(|(known, _)| match (known, caller) {
            (Some(known), Some(caller)) => std::ptr::eq(*known, caller),
            (None, None) => true,
            _ => false,
        });
    let index = position.unwrap_or_else(|| {
        window.callers.push((caller, CallerUsage::default()));
        window.callers.len() - 1
    });
    if let Some((_, entry)) = window.callers.get_mut(index) {
        match held {
            Some(held) => {
                entry.passes += 1;
                entry.held += held;
            }
            None => {
                entry.refused += 1;
                if let Some(owner) = refused_by {
                    tally(&mut entry.refused_by, owner);
                }
            }
        }
    }
    let elapsed = now.duration_since(window.since);
    if elapsed < HOLDER_USAGE_WINDOW {
        return;
    }
    let held: Duration = window.callers.iter().map(|(_, entry)| entry.held).sum();
    let passes: u64 = window.callers.iter().map(|(_, entry)| entry.passes).sum();
    let refused: u64 = window.callers.iter().map(|(_, entry)| entry.refused).sum();
    oteryn_error_codes::emit(
        DIAGNOSTIC_PROCESS,
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Info,
            "durability",
            "holder_window",
        )
        .field("window_ms", millis(elapsed))
        .field("held_ms", millis(held))
        .field("passes", oteryn_error_codes::FieldValue::U64(passes))
        .field("refused", oteryn_error_codes::FieldValue::U64(refused)),
    );
    window
        .callers
        .sort_by_key(|(_, entry)| std::cmp::Reverse(entry.held));
    for (caller, entry) in window.callers.iter().take(8) {
        let site = caller.map_or_else(|| "maintenance".to_owned(), ToString::to_string);
        let mut line = oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Info,
            "durability",
            "holder_usage",
        )
        .field("caller", oteryn_error_codes::FieldValue::Owned(site))
        .field("passes", oteryn_error_codes::FieldValue::U64(entry.passes))
        .field("held_ms", millis(entry.held))
        .field(
            "refused",
            oteryn_error_codes::FieldValue::U64(entry.refused),
        );
        if let Some(owner) = dominant(&entry.refused_by) {
            line = line.field(
                "refused_by",
                oteryn_error_codes::FieldValue::Owned(site_text(owner)),
            );
        }
        oteryn_error_codes::emit(DIAGNOSTIC_PROCESS, &line);
    }
    *usage = None;
}

/// Process name on the durability diagnostic lines (NBDIAG-4).
const DIAGNOSTIC_PROCESS: &str = "oteryn-game-server";

/// Whole milliseconds of `duration` as a numeric log field.
fn millis(duration: Duration) -> oteryn_error_codes::FieldValue<'static> {
    oteryn_error_codes::FieldValue::U64(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
}

/// Records which semantic pass has the holder checked out, and reports a pass that drops it
/// without finishing its operation: a cancelled caller or one that never ran the pass
/// (NBDIAG-4).
struct PassOwner {
    slot: Arc<StdMutex<HolderOwner>>,
    caller: &'static std::panic::Location<'static>,
    issued: Instant,
    finished: bool,
    request_ready_on_retirement: bool,
    running: bool,
    deadline: TokioInstant,
    /// The connection trace of the issuing task, when it has one (LOGDBG-C).
    trace: Option<[u8; 16]>,
}

impl PassOwner {
    fn checked_out(
        slot: &Arc<StdMutex<HolderOwner>>,
        caller: &'static std::panic::Location<'static>,
        issued: Instant,
        deadline: TokioInstant,
    ) -> Self {
        let trace = holder_trace();
        if let Ok(mut owner) = slot.lock() {
            *owner = Some((caller, issued, Some(deadline), trace));
        }
        record_checkout(caller, issued, trace);
        Self {
            slot: Arc::clone(slot),
            caller,
            issued,
            finished: false,
            request_ready_on_retirement: false,
            running: false,
            deadline,
            trace,
        }
    }

    fn checkout_ready(
        root: &DurabilityRoot,
        caller: Site,
        deadline: TokioInstant,
        semantic: bool,
    ) -> Option<DurabilityHolder> {
        let mut slot = root.holder_owner.lock().ok()?;
        let holder = root.pool.try_acquire()?;
        let issued = Instant::now();
        let trace = holder_trace();
        *slot = Some((caller, issued, semantic.then_some(deadline), trace));
        drop(slot);
        record_checkout(caller, issued, trace);
        let owner = Self {
            slot: Arc::clone(&root.holder_owner),
            caller,
            issued,
            finished: !semantic,
            request_ready_on_retirement: true,
            running: false,
            deadline,
            trace,
        };
        Some(DurabilityHolder::new(root, holder, owner))
    }

    /// `line` with this pass's connection trace, when it has one.
    fn emit(&self, line: oteryn_error_codes::Line<'_>) {
        let trace = self.trace.map(format_trace);
        let line = match trace.as_deref() {
            Some(trace) => line.trace(trace),
            None => line,
        };
        oteryn_error_codes::emit(DIAGNOSTIC_PROCESS, &line);
    }
}

impl Drop for PassOwner {
    fn drop(&mut self) {
        record_holder_usage(Some(self.caller), Some(self.issued.elapsed()));
        if !self.finished {
            self.emit(
                oteryn_error_codes::Line::new(
                    oteryn_error_codes::Level::Warn,
                    "durability",
                    "pass_dropped",
                )
                .field(
                    "caller",
                    oteryn_error_codes::FieldValue::Owned(self.caller.to_string()),
                )
                .field("held_ms", millis(self.issued.elapsed())),
            );
        }
        if let Ok(mut owner) = self.slot.lock()
            && owner.is_some_and(|(caller, issued, ..)| {
                std::ptr::eq(caller, self.caller) && issued == self.issued
            })
        {
            *owner = None;
        }
    }
}
/// A checked-out root connection. Its owner stays visible through SQLx's cleanup.
pub struct DurabilityHolder {
    holder: Option<PoolConnection<Postgres>>,
    owner: Option<PassOwner>,
    root: DurabilityRoot,
}

impl DurabilityHolder {
    fn new(root: &DurabilityRoot, holder: PoolConnection<Postgres>, owner: PassOwner) -> Self {
        Self {
            holder: Some(holder),
            owner: Some(owner),
            root: root.clone(),
        }
    }

    /// Borrow the underlying SQLx connection for transaction owners.
    pub fn pool_connection(&mut self) -> &mut PoolConnection<Postgres> {
        self.holder.as_mut().expect("live durability holder")
    }

    pub async fn return_to_pool_observed(&mut self) -> PoolConnectionReturnDisposition {
        self.return_to_pool_observed_until(Instant::now() + ROOT_RECOVERY_WINDOW)
            .await
    }

    pub async fn return_to_pool_observed_until(
        &mut self,
        deadline: Instant,
    ) -> PoolConnectionReturnDisposition {
        self.return_to_pool_observed_until_with_cause(deadline).await.0
    }

    pub async fn return_to_pool_observed_until_with_cause(
        &mut self,
        deadline: Instant,
    ) -> (PoolConnectionReturnDisposition, Option<&'static str>) {
        let Some(mut holder) = self.holder.take() else {
            return (PoolConnectionReturnDisposition::NoEvidence, Some("no_evidence"));
        };
        let release = HolderRelease::new(&self.root, self.owner.take());
        let result = holder.return_to_pool_observed_until_with_cause(deadline).await;
        drop(release);
        result
    }

    pub async fn close(mut self) -> Result<(), sqlx::Error> {
        let release = HolderRelease::new(&self.root, self.owner.take());
        let result = self.holder.take().expect("live durability holder").close().await;
        drop(release);
        result
    }

    /// Retire a connection whose transaction state cannot be proved.
    pub fn retire(mut self) {
        let release = HolderRelease::new(&self.root, self.owner.take());
        if let Some(holder) = self.holder.take() {
            drop(holder.detach());
        }
        drop(release);
    }
}

impl std::ops::Deref for DurabilityHolder {
    type Target = sqlx::PgConnection;

    fn deref(&self) -> &Self::Target {
        self.holder.as_deref().expect("live durability holder")
    }
}

impl std::ops::DerefMut for DurabilityHolder {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.pool_connection()
    }
}

impl Drop for DurabilityHolder {
    fn drop(&mut self) {
        let Some(mut holder) = self.holder.take() else { return };
        let owner = self.owner.take().expect("checkout owner");
        let deadline = owner.deadline;
        let running = owner.running;
        let release = HolderRelease::new(&self.root, Some(owner));
        if running {
            // Cancellation can interrupt a BEGIN or COMMIT before SQLx can
            // account for it. Retire the socket before handing off the slot.
            drop(holder.detach());
            drop(release);
            return;
        }
        let deadline = Instant::now() + deadline.saturating_duration_since(TokioInstant::now());
        let returned = holder.return_to_pool_observed_until(deadline);
        self.root.spawn_on_runtime(ObservedHolderReturn { returned, release }.finish());
    }
}

/// Field order matters if the cleanup task is cancelled before its first poll:
/// first drop SQLx's floated connection and its permit, then publish the release.
struct ObservedHolderReturn<F> {
    returned: F,
    release: HolderRelease,
}

impl<F: Future> ObservedHolderReturn<F> {
    async fn finish(self) {
        let _release = self.release;
        let _ = self.returned.await;
    }
}

struct HolderRelease {
    owner: Option<PassOwner>,
    returned: Arc<Notify>,
    demand: Arc<AtomicBool>,
    pool: PgPool,
}

impl HolderRelease {
    fn new(root: &DurabilityRoot, owner: Option<PassOwner>) -> Self {
        Self {
            owner,
            returned: Arc::clone(&root.holder_returned),
            demand: Arc::clone(&root.ready_demand),
            pool: root.pool.clone(),
        }
    }
}

impl Drop for HolderRelease {
    fn drop(&mut self) {
        let request_ready = self.owner.as_ref().is_some_and(|owner| owner.request_ready_on_retirement);
        drop(self.owner.take());
        if request_ready && self.pool.size() == 0 {
            self.demand.store(true, Ordering::Release);
        }
        self.returned.notify_waiters();
    }
}

const WP3_RUNTIME_WORKER_THREADS: usize = 1;
const WP3_RUNTIME_MAX_BLOCKING_THREADS: usize = 1;
const WP3_RUNTIME_WORKER_STACK_BYTES: usize = 2 * 1024 * 1024;
const STATEMENT_CACHE_CAPACITY: usize = 100;
const TLS_SERVER_NAME_MAX_BYTES: usize = 253;
const DATABASE_MAX_BYTES: usize = 63;
const USERNAME_MAX_BYTES: usize = 63;
const PASSWORD_MAX_BYTES: usize = 1_024;
const ROOT_CA_PEM_MAX_BYTES: usize = 22_768;
const RETAINED_CONFIG_MAX_BYTES: usize = 24_171;
const ROOT_CA_MAX_CERTIFICATES: usize = 4;
const ROOT_CA_MAX_DER_BYTES: usize = 4_096;
const ROOT_CA_MAX_AGGREGATE_DER_BYTES: usize = 16_384;
const ROOT_TOTAL_RESIDENT_BYTES: usize = 12_582_912;
const TRANSPORT_IP_TEXT_MAX_BYTES: usize = 39;

struct RootResidentLedger {
    used: AtomicUsize,
    limit: usize,
}

impl RootResidentLedger {
    const fn new(limit: usize) -> Self {
        Self {
            used: AtomicUsize::new(0),
            limit,
        }
    }

    fn try_reserve(&self, bytes: usize) -> Result<(), DurabilityError> {
        let mut current = self.used.load(Ordering::Acquire);
        loop {
            let next = current
                .checked_add(bytes)
                .ok_or(DurabilityError::RootUnavailable)?;
            if next > self.limit {
                return Err(DurabilityError::RootUnavailable);
            }
            match self.used.compare_exchange_weak(
                current,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(()),
                Err(observed) => current = observed,
            }
        }
    }

    fn release(&self, bytes: usize) {
        let released = self
            .used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                current.checked_sub(bytes)
            });
        debug_assert!(released.is_ok(), "root resident charge underflow");
    }

    #[cfg(test)]
    fn used(&self) -> usize {
        self.used.load(Ordering::Acquire)
    }
}

static ROOT_RESIDENT_LEDGER: RootResidentLedger =
    RootResidentLedger::new(ROOT_TOTAL_RESIDENT_BYTES);
static PRODUCTION_ROOT_ADMITTED: AtomicBool = AtomicBool::new(false);
static PRODUCTION_RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static PRODUCTION_RUNTIME_INIT: StdMutex<()> = StdMutex::new(());

struct ProductionRootAdmission {
    committed: bool,
}

impl ProductionRootAdmission {
    fn try_acquire() -> Result<Self, DurabilityError> {
        PRODUCTION_ROOT_ADMITTED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| DurabilityError::RootUnavailable)?;
        Ok(Self { committed: false })
    }

    fn commit(mut self) {
        self.committed = true;
    }
}

impl Drop for ProductionRootAdmission {
    fn drop(&mut self) {
        if !self.committed {
            PRODUCTION_ROOT_ADMITTED.store(false, Ordering::Release);
        }
    }
}

#[derive(Clone)]
enum RootLedgerHandle {
    Process(&'static RootResidentLedger),
    #[cfg(any(test, feature = "test-support"))]
    Test(Arc<RootResidentLedger>),
}

impl RootLedgerHandle {
    fn ledger(&self) -> &RootResidentLedger {
        match self {
            Self::Process(ledger) => ledger,
            #[cfg(any(test, feature = "test-support"))]
            Self::Test(ledger) => ledger,
        }
    }
}

struct RootBudgetAdapter {
    ledger: RootLedgerHandle,
}

impl ResourceBudget for RootBudgetAdapter {
    fn try_reserve(&self, bytes: usize) -> Result<(), BudgetError> {
        self.ledger
            .ledger()
            .try_reserve(bytes)
            .map_err(|_| BudgetError::Unavailable)
    }

    fn release(&self, bytes: usize) {
        self.ledger.ledger().release(bytes);
    }
}

struct RootIReservation {
    ledger: RootLedgerHandle,
    bytes: usize,
}

impl RootIReservation {
    fn try_new(ledger: RootLedgerHandle, bytes: usize) -> Result<Self, DurabilityError> {
        ledger.ledger().try_reserve(bytes)?;
        Ok(Self { ledger, bytes })
    }

    fn resource_budget(&self) -> Arc<dyn ResourceBudget> {
        Arc::new(RootBudgetAdapter {
            ledger: self.ledger.clone(),
        })
    }

    #[cfg(test)]
    fn bytes(&self) -> usize {
        self.bytes
    }
}

impl Drop for RootIReservation {
    fn drop(&mut self) {
        self.ledger.ledger().release(self.bytes);
    }
}

struct RootICharge {
    _reservation: Option<RootIReservation>,
}

fn checked_charge_add(total: usize, additional: usize) -> Result<usize, DurabilityError> {
    total
        .checked_add(additional)
        .ok_or(DurabilityError::RootUnavailable)
}

fn checked_runtime_stack_reservation(
    worker_stack_request: usize,
    blocking_pool_thread_cap: usize,
) -> Result<usize, DurabilityError> {
    worker_stack_request
        .checked_mul(blocking_pool_thread_cap)
        .ok_or(DurabilityError::RootUnavailable)
}

fn conservative_heap_resident_charge(requested: usize) -> Result<usize, DurabilityError> {
    if requested == 0 {
        return Ok(0);
    }
    let word = std::mem::size_of::<usize>();
    let alignment = word
        .checked_mul(2)
        .ok_or(DurabilityError::RootUnavailable)?;
    let metadata = word
        .checked_mul(2)
        .ok_or(DurabilityError::RootUnavailable)?;
    let minimum = word
        .checked_mul(4)
        .ok_or(DurabilityError::RootUnavailable)?;
    let with_metadata = requested
        .checked_add(metadata)
        .ok_or(DurabilityError::RootUnavailable)?;
    let rounded = with_metadata
        .checked_add(alignment - 1)
        .and_then(|value| value.checked_div(alignment))
        .and_then(|value| value.checked_mul(alignment))
        .ok_or(DurabilityError::RootUnavailable)?;
    Ok(rounded.max(minimum))
}

fn arc_allocation_request<T>() -> Result<usize, DurabilityError> {
    use std::alloc::Layout;
    let counters = Layout::array::<AtomicUsize>(2).map_err(|_| DurabilityError::RootUnavailable)?;
    let (layout, _) = counters
        .extend(Layout::new::<T>())
        .map_err(|_| DurabilityError::RootUnavailable)?;
    Ok(layout.pad_to_align().size())
}

fn root_i_reservation_bytes(lengths: [usize; 5]) -> Result<usize, DurabilityError> {
    let mut total = std::mem::size_of::<DurabilityRootConfig>()
        .checked_add(std::mem::size_of::<DurabilityRoot>())
        .ok_or(DurabilityError::RootUnavailable)?;

    for requested in lengths.into_iter().chain([
        TRANSPORT_IP_TEXT_MAX_BYTES,
        holder_queue::HOLDER_QUEUE_ALLOCATION_BYTES,
    ]) {
        total = checked_charge_add(total, conservative_heap_resident_charge(requested)?)?;
    }

    let maintenance = sqlx::pool::oteryn_wp3_root_maintenance_task_allocation_profile::<Postgres>();
    for connections in [ROOT_HOLDER_CONNECTIONS, RETAINED_RECEIPT_PUBLISHER_CONNECTIONS] {
        let pool_allocations = sqlx::pool::retained_pool_core_allocation_sizes::<Postgres>(
            connections,
        )
        .ok_or(DurabilityError::RootUnavailable)?;
        for requested in pool_allocations.into_iter().chain([
            maintenance.future_box_request,
            maintenance.task_cell_request,
        ]) {
            total = checked_charge_add(total, conservative_heap_resident_charge(requested)?)?;
        }
    }
    // The publisher pool retains a copy of the root's verified endpoint options.
    for requested in lengths.into_iter().chain([TRANSPORT_IP_TEXT_MAX_BYTES]) {
        total = checked_charge_add(total, conservative_heap_resident_charge(requested)?)?;
    }

    total = checked_charge_add(
        total,
        conservative_heap_resident_charge(arc_allocation_request::<tokio::runtime::Runtime>()?)?,
    )?;

    let runtime_profile = tokio::runtime::oteryn_wp3_dedicated_runtime_allocation_profile(
        WP3_RUNTIME_WORKER_THREADS,
        WP3_RUNTIME_MAX_BLOCKING_THREADS,
        WP3_RUNTIME_WORKER_STACK_BYTES,
    )
    .ok_or(DurabilityError::RootUnavailable)?;
    if runtime_profile.scheduler_worker_count != WP3_RUNTIME_WORKER_THREADS
        || runtime_profile.blocking_pool_thread_cap
            != WP3_RUNTIME_WORKER_THREADS + WP3_RUNTIME_MAX_BLOCKING_THREADS
        || runtime_profile.additional_blocking_worker_limit != WP3_RUNTIME_MAX_BLOCKING_THREADS
        || runtime_profile.worker_stack_request != WP3_RUNTIME_WORKER_STACK_BYTES
    {
        return Err(DurabilityError::RootUnavailable);
    }
    for requested in runtime_profile.heap_requests {
        if requested != 0 {
            total = checked_charge_add(total, conservative_heap_resident_charge(requested)?)?;
        }
    }
    // Tokio launches the mandatory scheduler worker through this same blocking
    // pool, whose configured cap is worker_threads + max_blocking_threads. Every
    // thread created by BlockingPool::spawn_thread inherits thread_stack_size,
    // so root I must reserve stack backing for the full reachable pool cap rather
    // than only the mandatory scheduler worker.
    let runtime_stack_reservation = checked_runtime_stack_reservation(
        runtime_profile.worker_stack_request,
        runtime_profile.blocking_pool_thread_cap,
    )?;
    total = checked_charge_add(total, runtime_stack_reservation)?;

    for requested in [
        arc_allocation_request::<AtomicBool>()?,
        arc_allocation_request::<Mutex<()>>()?,
        arc_allocation_request::<HolderPriority>()?,
        arc_allocation_request::<StdMutex<HolderQueue>>()?,
        arc_allocation_request::<RootICharge>()?,
        arc_allocation_request::<RootBudgetAdapter>()?,
        arc_allocation_request::<OnceLock<Option<PgPool>>>()?,
        arc_allocation_request::<
            std::sync::OnceLock<
                Option<Arc<oteryn_gameplay_durability::durability::staff::StaffTrust>>,
            >,
        >()?,
    ] {
        total = checked_charge_add(total, conservative_heap_resident_charge(requested)?)?;
    }

    Ok(total)
}

struct FixedText<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> FixedText<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    fn as_str(&self) -> Result<&str, DurabilityError> {
        std::str::from_utf8(&self.bytes[..self.len]).map_err(|_| DurabilityError::RootUnavailable)
    }
}

impl<const N: usize> fmt::Write for FixedText<N> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let end = self.len.checked_add(value.len()).ok_or(fmt::Error)?;
        if end > N {
            return Err(fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(value.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn retain_transport_ip_text(transport_ip: IpAddr) -> Result<String, DurabilityError> {
    let mut text = FixedText::<TRANSPORT_IP_TEXT_MAX_BYTES>::new();
    write!(&mut text, "{transport_ip}").map_err(|_| DurabilityError::RootUnavailable)?;
    retain_exact_string(text.as_str()?)
}

fn checked_retained_config_input_len(lengths: [usize; 5]) -> Result<usize, DurabilityError> {
    lengths.into_iter().try_fold(0usize, |total, length| {
        total
            .checked_add(length)
            .ok_or(DurabilityError::RootUnavailable)
    })
}

fn validate_retained_config_input_lengths(lengths: [usize; 5]) -> Result<usize, DurabilityError> {
    let [tls, database, username, password, root_ca] = lengths;
    let aggregate = checked_retained_config_input_len(lengths)?;
    if tls > TLS_SERVER_NAME_MAX_BYTES
        || database > DATABASE_MAX_BYTES
        || username > USERNAME_MAX_BYTES
        || password > PASSWORD_MAX_BYTES
        || root_ca > ROOT_CA_PEM_MAX_BYTES
        || aggregate > RETAINED_CONFIG_MAX_BYTES
    {
        return Err(DurabilityError::RootUnavailable);
    }
    Ok(aggregate)
}

fn validate_dns_server_name(name: &str) -> Result<(), DurabilityError> {
    if !name.is_ascii() || name.ends_with('.') || name.parse::<IpAddr>().is_ok() {
        return Err(DurabilityError::RootUnavailable);
    }
    for label in name.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty()
            || bytes.len() > 63
            || !bytes[0].is_ascii_alphanumeric()
            || !bytes[bytes.len() - 1].is_ascii_alphanumeric()
            || bytes
                .iter()
                .any(|byte| !byte.is_ascii_alphanumeric() && *byte != b'-')
        {
            return Err(DurabilityError::RootUnavailable);
        }
    }
    Ok(())
}

fn checked_root_der_total(current: usize, next: usize) -> Result<usize, DurabilityError> {
    let total = current
        .checked_add(next)
        .ok_or(DurabilityError::RootUnavailable)?;
    if total > ROOT_CA_MAX_AGGREGATE_DER_BYTES {
        return Err(DurabilityError::RootUnavailable);
    }
    Ok(total)
}

fn validate_root_ca_pem(root_ca_pem: &[u8]) -> Result<(), DurabilityError> {
    if !root_ca_pem.is_ascii() {
        return Err(DurabilityError::RootUnavailable);
    }

    let has_crlf = root_ca_pem.windows(2).any(|window| window == b"\r\n");
    for (index, byte) in root_ca_pem.iter().copied().enumerate() {
        if byte == b'\r' && root_ca_pem.get(index + 1).copied() != Some(b'\n') {
            return Err(DurabilityError::RootUnavailable);
        }
        if has_crlf
            && byte == b'\n'
            && index
                .checked_sub(1)
                .and_then(|i| root_ca_pem.get(i))
                .copied()
                != Some(b'\r')
        {
            return Err(DurabilityError::RootUnavailable);
        }
        if !has_crlf && byte == b'\r' {
            return Err(DurabilityError::RootUnavailable);
        }
    }

    let text = std::str::from_utf8(root_ca_pem).map_err(|_| DurabilityError::RootUnavailable)?;
    let mut lines: Vec<&str> = if has_crlf {
        text.split("\r\n").collect()
    } else {
        text.split('\n').collect()
    };
    if lines.last() == Some(&"") {
        lines.pop();
    }
    if lines.is_empty() || lines.iter().any(|line| line.is_empty()) {
        return Err(DurabilityError::RootUnavailable);
    }

    let mut index = 0usize;
    let mut certificate_count = 0usize;
    let mut aggregate_der = 0usize;
    while index < lines.len() {
        if lines[index] != "-----BEGIN CERTIFICATE-----" {
            return Err(DurabilityError::RootUnavailable);
        }
        certificate_count = certificate_count
            .checked_add(1)
            .ok_or(DurabilityError::RootUnavailable)?;
        if certificate_count > ROOT_CA_MAX_CERTIFICATES {
            return Err(DurabilityError::RootUnavailable);
        }
        index += 1;

        let start = index;
        while index < lines.len() && lines[index] != "-----END CERTIFICATE-----" {
            index += 1;
        }
        if start == index || index >= lines.len() {
            return Err(DurabilityError::RootUnavailable);
        }
        let encoded_lines = &lines[start..index];
        if encoded_lines
            .iter()
            .take(encoded_lines.len().saturating_sub(1))
            .any(|line| line.len() != 64)
            || encoded_lines
                .last()
                .is_none_or(|line| line.is_empty() || line.len() > 64)
        {
            return Err(DurabilityError::RootUnavailable);
        }

        let encoded_len = encoded_lines.iter().try_fold(0usize, |total, line| {
            total
                .checked_add(line.len())
                .ok_or(DurabilityError::RootUnavailable)
        })?;
        if encoded_len % 4 != 0 {
            return Err(DurabilityError::RootUnavailable);
        }
        let mut encoded = String::with_capacity(encoded_len);
        for line in encoded_lines {
            encoded.push_str(line);
        }
        let padding = encoded
            .as_bytes()
            .iter()
            .rev()
            .take_while(|byte| **byte == b'=')
            .count();
        if padding > 2
            || encoded.as_bytes()[..encoded.len().saturating_sub(padding)].contains(&b'=')
        {
            return Err(DurabilityError::RootUnavailable);
        }
        let decoded_len = encoded_len
            .checked_div(4)
            .and_then(|groups| groups.checked_mul(3))
            .and_then(|bytes| bytes.checked_sub(padding))
            .ok_or(DurabilityError::RootUnavailable)?;
        if decoded_len > ROOT_CA_MAX_DER_BYTES {
            return Err(DurabilityError::RootUnavailable);
        }
        let decoded = STANDARD
            .decode(encoded.as_bytes())
            .map_err(|_| DurabilityError::RootUnavailable)?;
        if decoded.len() != decoded_len {
            return Err(DurabilityError::RootUnavailable);
        }
        aggregate_der = checked_root_der_total(aggregate_der, decoded_len)?;
        index += 1;
    }

    if certificate_count == 0 {
        return Err(DurabilityError::RootUnavailable);
    }
    Ok(())
}

fn retain_exact_string(input: &str) -> Result<String, DurabilityError> {
    let mut retained = String::with_capacity(input.len());
    if retained.capacity() != input.len() {
        return Err(DurabilityError::RootUnavailable);
    }
    retained.push_str(input);
    Ok(retained)
}

fn retain_exact_bytes(input: &[u8]) -> Result<Vec<u8>, DurabilityError> {
    let mut retained = Vec::with_capacity(input.len());
    if retained.capacity() != input.len() {
        return Err(DurabilityError::RootUnavailable);
    }
    retained.extend_from_slice(input);
    Ok(retained)
}

/// Explicit first-slice configuration for the process durability root.
///
/// Every identity- and secret-bearing field is supplied by the caller. Building
/// the SQLx profile from this value never consults `PG*`, passfiles, OS-user
/// defaults, Unix-domain-socket discovery, client certificates, or implicit
/// trust roots.
pub struct DurabilityRootConfig {
    port: u16,
    transport_ip_text: String,
    tls_server_name: String,
    database: String,
    username: String,
    password: String,
    root_ca_pem: Vec<u8>,
    root_i_reservation: RootIReservation,
    production_admission: Option<ProductionRootAdmission>,
}

impl DurabilityRootConfig {
    pub fn new(
        transport_ip: IpAddr,
        port: u16,
        tls_server_name: &str,
        database: &str,
        username: &str,
        password: &str,
        root_ca_pem: &[u8],
    ) -> Result<Self, DurabilityError> {
        Self::new_with_ledger(
            transport_ip,
            port,
            tls_server_name,
            database,
            username,
            password,
            root_ca_pem,
            RootLedgerHandle::Process(&ROOT_RESIDENT_LEDGER),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new_with_isolated_test_ledger(
        transport_ip: IpAddr,
        port: u16,
        tls_server_name: &str,
        database: &str,
        username: &str,
        password: &str,
        root_ca_pem: &[u8],
    ) -> Result<Self, DurabilityError> {
        Self::new_with_ledger(
            transport_ip,
            port,
            tls_server_name,
            database,
            username,
            password,
            root_ca_pem,
            RootLedgerHandle::Test(Arc::new(RootResidentLedger::new(ROOT_TOTAL_RESIDENT_BYTES))),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_ledger(
        transport_ip: IpAddr,
        port: u16,
        tls_server_name: &str,
        database: &str,
        username: &str,
        password: &str,
        root_ca_pem: &[u8],
        ledger: RootLedgerHandle,
    ) -> Result<Self, DurabilityError> {
        let lengths = [
            tls_server_name.len(),
            database.len(),
            username.len(),
            password.len(),
            root_ca_pem.len(),
        ];
        let aggregate = validate_retained_config_input_lengths(lengths)?;
        if port == 0
            || tls_server_name.trim().is_empty()
            || tls_server_name.parse::<IpAddr>().is_ok()
            || database.trim().is_empty()
            || username.trim().is_empty()
            || password.is_empty()
            || root_ca_pem.is_empty()
        {
            return Err(DurabilityError::InvalidConfiguration);
        }
        validate_dns_server_name(tls_server_name)?;
        validate_root_ca_pem(root_ca_pem)?;

        let production_admission = if matches!(&ledger, RootLedgerHandle::Process(_)) {
            Some(ProductionRootAdmission::try_acquire()?)
        } else {
            None
        };
        let reservation_bytes = root_i_reservation_bytes(lengths)?;
        let root_i_reservation = RootIReservation::try_new(ledger, reservation_bytes)?;

        let transport_ip_text = retain_transport_ip_text(transport_ip)?;
        let tls_server_name = retain_exact_string(tls_server_name)?;
        let database = retain_exact_string(database)?;
        let username = retain_exact_string(username)?;
        let password = retain_exact_string(password)?;
        let root_ca_pem = retain_exact_bytes(root_ca_pem)?;
        let retained_capacity = checked_retained_config_input_len([
            tls_server_name.capacity(),
            database.capacity(),
            username.capacity(),
            password.capacity(),
            root_ca_pem.capacity(),
        ])?;
        if retained_capacity != aggregate
            || transport_ip_text.capacity() > TRANSPORT_IP_TEXT_MAX_BYTES
        {
            return Err(DurabilityError::RootUnavailable);
        }

        Ok(Self {
            port,
            transport_ip_text,
            tls_server_name,
            database,
            username,
            password,
            root_ca_pem,
            root_i_reservation,
            production_admission,
        })
    }

    fn into_connect_options(
        self,
    ) -> (
        PgConnectOptions,
        PgConnectOptions,
        RootIReservation,
        Option<ProductionRootAdmission>,
    ) {
        let Self {
            port,
            transport_ip_text,
            tls_server_name,
            database,
            username,
            password,
            root_ca_pem,
            root_i_reservation,
            production_admission,
        } = self;
        let resource_budget = root_i_reservation.resource_budget();
        let options = PgConnectOptions::new_without_environment_owned(
            tls_server_name,
            transport_ip_text,
            port,
            database,
            username,
            password,
        )
        .ssl_mode(PgSslMode::VerifyFull)
        .ssl_root_cert_from_pem(root_ca_pem)
        .ssl_use_default_roots(false)
        .ssl_client_auth_none()
        .ssl_tls13_only(true)
        .ssl_session_resumption(false)
        .authentication_policy(PgAuthenticationPolicy::ScramSha256)
        .statement_cache_capacity(STATEMENT_CACHE_CAPACITY);
        // The chat relay pool (CHAT-2B) takes the same verified endpoint and credentials but
        // stays outside the WP3 root budget: it is a separate pool on the node runtime and
        // never carries durability work. The retained-receipt publisher takes the budgeted
        // options below through its own accessor.
        let relay_options = options.clone();
        let options = options.oteryn_wp3_resource_budget(resource_budget);
        (
            options,
            relay_options,
            root_i_reservation,
            production_admission,
        )
    }
}

/// Build the accepted lazy max-one pool without establishing a connection.
///
/// Connection establishment is deliberately left to serialized root
/// maintenance; active work must use a ready-only `try_begin()` path.
#[cfg(test)]
fn build_root_pool(config: DurabilityRootConfig) -> (PgPool, RootIReservation) {
    let (options, _relay_options, root_i_reservation, _admission) = config.into_connect_options();
    let pool = PgPoolOptions::new()
        .max_connections(ROOT_HOLDER_CONNECTIONS)
        .min_connections(0)
        .acquire_timeout(ROOT_RECOVERY_WINDOW)
        .idle_timeout(HOLDER_IDLE_TIMEOUT)
        .max_lifetime(HOLDER_MAX_LIFETIME)
        .connect_lazy_with(options);
    (pool, root_i_reservation)
}

fn build_wp3_runtime_owned() -> Result<tokio::runtime::Runtime, DurabilityError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WP3_RUNTIME_WORKER_THREADS)
        .max_blocking_threads(WP3_RUNTIME_MAX_BLOCKING_THREADS)
        .thread_stack_size(WP3_RUNTIME_WORKER_STACK_BYTES)
        .enable_io()
        .enable_time()
        .build()
        .map_err(|_| DurabilityError::RootUnavailable)?;
    if runtime.handle().runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        return Err(DurabilityError::RootUnavailable);
    }
    Ok(runtime)
}

fn production_runtime_handle() -> Result<tokio::runtime::Handle, DurabilityError> {
    if let Some(runtime) = PRODUCTION_RUNTIME.get() {
        return Ok(runtime.handle().clone());
    }

    let _init = match PRODUCTION_RUNTIME_INIT.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(runtime) = PRODUCTION_RUNTIME.get() {
        return Ok(runtime.handle().clone());
    }

    PRODUCTION_RUNTIME
        .set(build_wp3_runtime_owned()?)
        .map_err(|_| DurabilityError::RootUnavailable)?;
    Ok(PRODUCTION_RUNTIME
        .get()
        .ok_or(DurabilityError::RootUnavailable)?
        .handle()
        .clone())
}

fn build_production_root_pool(
    config: DurabilityRootConfig,
    handle: &tokio::runtime::Handle,
) -> (
    PgPool,
    PgConnectOptions,
    RootIReservation,
    Option<ProductionRootAdmission>,
    tokio::runtime::OterynWp3TaskAllocationProfile,
) {
    let (options, relay_options, root_i_reservation, admission) = config.into_connect_options();
    let (pool, maintenance_profile) = PgPoolOptions::new()
        .max_connections(ROOT_HOLDER_CONNECTIONS)
        .min_connections(0)
        .acquire_timeout(ROOT_RECOVERY_WINDOW)
        .idle_timeout(HOLDER_IDLE_TIMEOUT)
        .max_lifetime(HOLDER_MAX_LIFETIME)
        .connect_lazy_with_oteryn_wp3_runtime(options, handle);
    (
        pool,
        relay_options,
        root_i_reservation,
        admission,
        maintenance_profile,
    )
}

/// Process-scoped owner of the accepted max-one durability holder.
///
/// Active work may only take an already-idle holder through
/// [`DurabilityRoot::try_acquire_ready`]. Connection establishment is confined
/// to [`DurabilityRoot::maintain_ready_once`], which consumes one coalesced
/// demand and never loops or self-retries.
#[derive(Clone)]
enum RootRuntime {
    Dedicated(tokio::runtime::Handle),
    #[cfg(any(test, feature = "test-support"))]
    OwnedTestFixture {
        runtime: Arc<tokio::runtime::Runtime>,
        quest_clock: Arc<std::sync::atomic::AtomicI64>,
    },
    #[cfg(any(test, feature = "test-support"))]
    AmbientTestFixture {
        quest_clock: Arc<std::sync::atomic::AtomicI64>,
    },
}

impl RootRuntime {
    fn handle(&self) -> Option<&tokio::runtime::Handle> {
        match self {
            Self::Dedicated(handle) => Some(handle),
            #[cfg(any(test, feature = "test-support"))]
            Self::OwnedTestFixture { runtime, .. } => Some(runtime.handle()),
            #[cfg(any(test, feature = "test-support"))]
            Self::AmbientTestFixture { .. } => None,
        }
    }
}

#[derive(Clone)]
pub struct DurabilityRoot {
    pool: PgPool,
    runtime: RootRuntime,
    ready_demand: Arc<AtomicBool>,
    /// Signalled each time the holder is observed back in the idle pool (NODEBOOT-1).
    holder_returned: Arc<Notify>,
    maintenance: Arc<Mutex<()>>,
    holder_priority: Arc<HolderPriority>,
    /// Refused owners in arrival order; an idle holder is kept for the oldest waiting one.
    holder_queue: Arc<StdMutex<HolderQueue>>,
    /// Which semantic pass has the holder checked out (NBDIAG-4).
    holder_owner: Arc<StdMutex<HolderOwner>>,
    /// The deadline of the next semantic pass in milliseconds, shared by every clone:
    /// `DB_PASS_DEADLINE` except while a [`BootPassDeadline`] guard lives.
    pass_deadline_millis: Arc<AtomicU64>,
    /// Connect options for the chat relay pool (CHAT-2B): the root endpoint without the WP3
    /// budget. `None` when the root was built without them.
    relay_options: Option<Box<PgConnectOptions>>,
    /// The separate connection for retained-receipt publishers and indexed USE existence reads.
    retained_receipt_publisher_pool: Arc<OnceLock<Option<PgPool>>>,
    _root_i_charge: Option<Arc<RootICharge>>,
    pub(super) staff_trust: Arc<
        std::sync::OnceLock<Option<Arc<oteryn_gameplay_durability::durability::staff::StaffTrust>>>,
    >,
}

/// Exact receipt families probed before handing ordinary USE to its live owner.
#[derive(Clone, Copy)]
pub enum PlainUseReceipt {
    Cake,
    CoinExchange,
    ConsumeTransform,
    Craft,
    DromeCube,
    Gourmet,
    Hireling,
    HouseDecoration,
    KooldownAid,
    MapHarvest,
    QuestCarried(crate::domain::CharacterId),
    Timed([u8; 16]),
}

#[derive(Clone, Copy)]
pub enum NpcTalkReceipt {
    BankRobberyReturn,
    HirelingFood,
    HirelingPackage,
    Trade,
}

/// Foreground preference lasts until this owner finishes or its future is cancelled.
/// Retaining its root charge keeps the arbitration allocation under root custody.
#[must_use = "foreground preference ends when the guard is dropped"]
pub struct ForegroundDemand {
    _demand: foreground::ForegroundDemand,
    _root_i_charge: Option<Arc<RootICharge>>,
}

/// While it lives, every semantic pass of its root runs under the boot deadline
/// (NODE-BOOT-DEADLINE-1); dropping it restores `DB_PASS_DEADLINE`. Guards do not nest.
#[must_use = "the boot deadline ends when the guard is dropped"]
pub struct BootPassDeadline {
    pass_deadline_millis: Arc<AtomicU64>,
}

impl Drop for BootPassDeadline {
    fn drop(&mut self) {
        self.pass_deadline_millis
            .store(DB_PASS_DEADLINE_MILLIS, Ordering::Release);
    }
}

tokio::task_local! {
    static PERIODIC_LOCK_BUDGET: ();
}

impl DurabilityRoot {
    /// Cap each PostgreSQL lock wait while periodic equipment maintenance owns the spell lane.
    pub fn with_periodic_lock_budget<F: Future>(&self, future: F) -> impl Future<Output = F::Output> {
        PERIODIC_LOCK_BUDGET.scope((), Box::pin(future))
    }

    /// Classifies scheduled work, including its ordinary semantic passes, as background.
    /// Its independent owner key survives awaits and is inherited by `spawn_task`.
    /// Shared helpers cannot promote it to foreground or keep a retry ticket.
    pub fn with_background_holder<F: Future>(future: F) -> impl Future<Output = F::Output> {
        static NEXT_BACKGROUND: AtomicU64 = AtomicU64::new(0);
        // Boxed before the async body: an async fn stores its argument in its own layout.
        let future = Box::pin(future);
        async move {
            holder_queue::spawned_for(
                holder_queue::OwnerKey::Background(NEXT_BACKGROUND.fetch_add(1, Ordering::Relaxed)),
                future,
            )
            .await
        }
    }

    /// Keeps one background fairness grant across all passes of a bounded operation.
    /// The holder is still checked out non-blockingly for each pass; completion or
    /// cancellation drops the grant, including when the caller is a long-lived scheduler.
    pub fn with_background_operation<F: Future>(
        &self,
        future: F,
    ) -> impl Future<Output = F::Output> {
        // Bound layout depth when scheduler units nest task-local grant scopes. Boxed
        // before the async body: an async fn stores its argument in its own layout.
        let future = Box::pin(future);
        async move {
            if holder_queue::is_background() {
                foreground::operation(&self.holder_priority, future).await
            } else {
                future.await
            }
        }
    }

    /// Runs one bounded scheduler unit and reports whether it consumed a grant.
    /// Schedulers use acquisition (including empty reads) to resume past completed
    /// units, while a refused unit retains its place. Do not wrap a sweep.
    pub fn with_background_operation_progress<F: Future>(
        &self,
        future: F,
    ) -> impl Future<Output = (F::Output, bool)> {
        let future = Box::pin(future);
        async move {
            if holder_queue::is_background() {
                foreground::operation_progress(&self.holder_priority, future).await
            } else {
                (future.await, true)
            }
        }
    }

    /// Observe progress in a sweep without granting it access. Excludes any
    /// caller grant for this scope; each item establishes its own operation.
    pub fn with_background_sweep_progress<F: Future>(
        &self,
        future: F,
    ) -> impl Future<Output = (F::Output, bool)> {
        let future = Box::pin(future);
        async move {
            if holder_queue::is_background() {
                foreground::sweep_progress(&self.holder_priority, future).await
            } else {
                (future.await, true)
            }
        }
    }

    pub(crate) fn next_house_disposition(&self, count: usize) -> Option<usize> {
        holder_queue::is_background().then(||
            self.holder_priority.house_cursor.fetch_add(1, Ordering::Relaxed) % count.max(1))
    }

    /// Longest semantic-pass deadline a boot step may take (NODE-BOOT-DEADLINE-1).
    pub const MAX_BOOT_PASS_DEADLINE: Duration = Duration::from_secs(60);

    pub fn new(config: DurabilityRootConfig) -> Result<Self, DurabilityError> {
        let production = config.production_admission.is_some();
        let expected_maintenance =
            sqlx::pool::oteryn_wp3_root_maintenance_task_allocation_profile::<Postgres>();

        let runtime = if production {
            RootRuntime::Dedicated(production_runtime_handle()?)
        } else {
            #[cfg(any(test, feature = "test-support"))]
            {
                RootRuntime::OwnedTestFixture {
                    runtime: Arc::new(build_wp3_runtime_owned()?),
                    quest_clock: quest_clock::new(),
                }
            }
            #[cfg(not(any(test, feature = "test-support")))]
            {
                return Err(DurabilityError::RootUnavailable);
            }
        };
        let runtime_handle = runtime.handle().ok_or(DurabilityError::RootUnavailable)?;
        let (pool, relay_options, root_i_reservation, admission, actual_maintenance) =
            build_production_root_pool(config, runtime_handle);
        if actual_maintenance != expected_maintenance {
            return Err(DurabilityError::RootUnavailable);
        }

        let root_i_charge = if production {
            std::mem::forget(root_i_reservation);
            let admission = admission.ok_or(DurabilityError::RootUnavailable)?;
            admission.commit();
            None
        } else {
            Some(Arc::new(RootICharge {
                _reservation: Some(root_i_reservation),
            }))
        };

        Ok(Self {
            pool,
            runtime,
            ready_demand: Arc::new(AtomicBool::new(true)),
            holder_owner: Arc::new(StdMutex::new(None)),
            holder_returned: Arc::new(Notify::new()),
            maintenance: Arc::new(Mutex::new(())),
            holder_priority: Arc::default(),
            holder_queue: Arc::default(),
            pass_deadline_millis: Arc::new(AtomicU64::new(DB_PASS_DEADLINE_MILLIS)),
            relay_options: Some(Box::new(relay_options)),
            retained_receipt_publisher_pool: Arc::default(),
            _root_i_charge: root_i_charge,
            staff_trust: Arc::default(),
        })
    }

    /// Connect options for the World chat relay pool (CHAT-2B): the root's verified endpoint
    /// and credentials without the WP3 root budget. The relay pool is separate from the root
    /// holder and carries no durability work.
    pub fn chat_relay_connect_options(&self) -> Option<PgConnectOptions> {
        self.relay_options.as_deref().cloned()
    }

    /// The same verified endpoint and WP3 resource budget as the ordinary holder.
    fn retained_receipt_publisher_connect_options(&self) -> PgConnectOptions {
        self.pool.connect_options().as_ref().clone()
    }

    pub(super) fn retained_receipt_publisher_pool(&self) -> Result<&PgPool, DurabilityError> {
        let runtime = match self.runtime.handle() {
            Some(handle) => handle.clone(),
            None => tokio::runtime::Handle::try_current()
                .map_err(|_| DurabilityError::RootUnavailable)?,
        };
        self.retained_receipt_publisher_pool
            .get_or_init(|| {
                let (pool, maintenance) = PgPoolOptions::new()
                    .max_connections(RETAINED_RECEIPT_PUBLISHER_CONNECTIONS)
                    .min_connections(0)
                    .acquire_timeout(DB_PASS_DEADLINE)
                    .idle_timeout(HOLDER_IDLE_TIMEOUT)
                    .max_lifetime(HOLDER_MAX_LIFETIME)
                    .connect_lazy_with_oteryn_wp3_runtime(
                        self.retained_receipt_publisher_connect_options(),
                        &runtime,
                    );
                (maintenance
                    == sqlx::pool::oteryn_wp3_root_maintenance_task_allocation_profile::<Postgres>())
                .then_some(pool)
            })
            .as_ref()
            .ok_or(DurabilityError::RootUnavailable)
    }

    /// Existence is a bounded read on the existing receipt-publisher connection.
    /// A hit is historical evidence only: the owning semantic pass must still
    /// verify the original intent and all applicable current fences.
    pub async fn plain_use_receipt_exists(
        &self,
        family: PlainUseReceipt,
        command: crate::foundation::CommandRef,
    ) -> Result<bool, DurabilityError> {
        let sql = match family {
            PlainUseReceipt::Cake => "SELECT EXISTS(SELECT 1 FROM game_cake_bite_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            PlainUseReceipt::CoinExchange => "SELECT EXISTS(SELECT 1 FROM game_coin_exchange_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            PlainUseReceipt::ConsumeTransform => "SELECT EXISTS(SELECT 1 FROM game_item_consume_transform_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            PlainUseReceipt::Craft => "SELECT EXISTS(SELECT 1 FROM game_item_craft_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            PlainUseReceipt::DromeCube => "SELECT EXISTS(SELECT 1 FROM game_item_use_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric AND cause_kind=578)",
            PlainUseReceipt::Gourmet => "SELECT EXISTS(SELECT 1 FROM game_hireling_gourmet_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            PlainUseReceipt::Hireling => "SELECT EXISTS(SELECT 1 FROM game_house_hireling_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            PlainUseReceipt::HouseDecoration => "SELECT EXISTS(SELECT 1 FROM game_house_base_decoration_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            PlainUseReceipt::KooldownAid => "SELECT EXISTS(SELECT 1 FROM game_item_use_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric AND cause_kind=527 AND source_definition_production_key='oteryn:item.tibia.i36723')",
            PlainUseReceipt::MapHarvest => "SELECT EXISTS(SELECT 1 FROM game_terrain_tool_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            PlainUseReceipt::QuestCarried(_) => "SELECT EXISTS(
                SELECT 1 FROM game_quest_callback_consumptions WHERE character_id=encode($3,'hex')::uuid AND cause_id=encode($1,'hex')::uuid AND cause_ordinal=$2::text::numeric
                UNION ALL SELECT 1 FROM game_quest_world_tool_reads WHERE character_id=encode($3,'hex')::uuid AND cause_id=encode($1,'hex')::uuid AND cause_ordinal=$2::text::numeric)",
            PlainUseReceipt::Timed(_) => "SELECT EXISTS(SELECT 1 FROM game_item_timed_commands WHERE session_id=encode($1,'hex')::uuid AND transaction_id=$2::text::uuid)",
        };
        let key = match family {
            PlainUseReceipt::Timed(transaction) => transaction.iter().map(|byte| format!("{byte:02x}")).collect(),
            _ => command.command_id().get().to_string(),
        };
        let session = command.game_session_id();
        let mut query = sqlx::query_scalar(sql).bind(session.as_bytes().as_slice()).bind(key);
        if let PlainUseReceipt::QuestCarried(ref character) = family {
            query = query.bind(character.as_bytes().as_slice());
        }
        self.read_gameplay_scalar(query, TokioInstant::now() + DB_PASS_DEADLINE).await
    }

    /// Route selection only. The mechanic owner still proves current custody, revision and fences.
    pub async fn plain_use_item_definition(
        &self,
        item: [u8; 16],
        world: crate::foundation::WorldId,
        deadline: tokio::time::Instant,
    ) -> Result<Option<crate::domain::item_definition::TypedDefinitionRef>, DurabilityError> {
        let definition: Option<Vec<String>> = self.read_gameplay_scalar(
            sqlx::query_scalar(
                "SELECT (SELECT ARRAY[definition_family::text, definition_production_key::text, definition_revision_ref::text]
                           FROM game_item_instances
                          WHERE item_instance_id=encode($1,'hex')::uuid
                            AND world_id=encode($2,'hex')::uuid AND lifecycle=1)",
            )
            .bind(item.as_slice())
            .bind(world.as_bytes().as_slice()),
            deadline,
        ).await?;
        definition.map(|parts| {
            let [family, production_key, revision_ref] = parts.try_into()
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            Ok(crate::domain::item_definition::TypedDefinitionRef { family, production_key, revision_ref })
        }).transpose()
    }

    /// Exact historical evidence only. Positive keys still go through their owning replay.
    pub async fn npc_talk_receipt_exists(
        &self,
        family: NpcTalkReceipt,
        character: crate::domain::CharacterId,
        command: crate::foundation::CommandRef,
        deadline: TokioInstant,
    ) -> Result<bool, DurabilityError> {
        let sql = match family {
            NpcTalkReceipt::BankRobberyReturn => "SELECT EXISTS(SELECT 1 FROM game_bank_robbery_returns WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            NpcTalkReceipt::HirelingFood => "SELECT EXISTS(SELECT 1 FROM game_hireling_food_receipts WHERE character_id=encode($3,'hex')::uuid AND game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            NpcTalkReceipt::HirelingPackage => "SELECT EXISTS(SELECT 1 FROM game_hireling_package_receipts p JOIN game_npc_trades t USING(transaction_id) WHERE t.character_id=encode($3,'hex')::uuid AND t.game_session_id=encode($1,'hex')::uuid AND t.command_id=$2::text::numeric)",
            NpcTalkReceipt::Trade => "SELECT EXISTS(SELECT 1 FROM game_npc_trades WHERE character_id=encode($3,'hex')::uuid AND game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
        };
        let session = command.game_session_id();
        let mut query = sqlx::query_scalar(sql)
            .bind(session.as_bytes().as_slice())
            .bind(command.command_id().get().to_string());
        if !matches!(family, NpcTalkReceipt::BankRobberyReturn) {
            query = query.bind(character.as_bytes().as_slice());
        }
        self.read_gameplay_scalar(query, deadline).await
    }

    pub(super) async fn read_gameplay_scalar<T>(
        &self,
        query: sqlx::query::QueryScalar<'_, Postgres, T, sqlx::postgres::PgArguments>,
        deadline: tokio::time::Instant,
    ) -> Result<T, DurabilityError>
    where
        T: Send + Unpin + for<'r> sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
    {
        self.read_gameplay_scalar_observed(query, deadline, None).await
    }

    pub(super) async fn read_gameplay_scalar_observed<T>(
        &self,
        query: sqlx::query::QueryScalar<'_, Postgres, T, sqlx::postgres::PgArguments>,
        deadline: TokioInstant,
        operation: Option<&'static str>,
    ) -> Result<T, DurabilityError>
    where
        T: Send + Unpin + for<'r> sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
    {
        let pool = self.retained_receipt_publisher_pool()?;
        let acquired = observe_receipt_probe(operation, "pg_pool", deadline, pool.acquire()).await;
        let mut connection = acquired.map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        match observe_receipt_probe(operation, "pg_query", deadline, query.fetch_one(&mut *connection)).await {
            Ok(result) => result.map_err(Into::into),
            Err(_) => {
                connection.close_on_drop();
                Err(DurabilityError::RootPassDeadlineExceeded)
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    #[allow(dead_code)]
    pub fn connect_test_runtime(database_url: &str) -> Result<Self, DurabilityError> {
        // Exercise the production SQL wire profile in every root-backed PG fixture.
        let options = database_url
            .parse::<PgConnectOptions>()?
            .oteryn_wp3_resource_budget(Arc::new(RootBudgetAdapter {
                ledger: RootLedgerHandle::Test(Arc::new(RootResidentLedger::new(
                    ROOT_TOTAL_RESIDENT_BYTES,
                ))),
            }));
        Ok(Self {
            pool: PgPoolOptions::new()
                .max_connections(ROOT_HOLDER_CONNECTIONS)
                .min_connections(0)
                .acquire_timeout(ROOT_RECOVERY_WINDOW)
                .idle_timeout(HOLDER_IDLE_TIMEOUT)
                .max_lifetime(HOLDER_MAX_LIFETIME)
                .connect_lazy_with(options),
            runtime: RootRuntime::AmbientTestFixture {
                quest_clock: quest_clock::new(),
            },
            ready_demand: Arc::new(AtomicBool::new(true)),
            holder_owner: Arc::new(StdMutex::new(None)),
            holder_returned: Arc::new(Notify::new()),
            maintenance: Arc::new(Mutex::new(())),
            holder_priority: Arc::default(),
            holder_queue: Arc::default(),
            pass_deadline_millis: Arc::new(AtomicU64::new(DB_PASS_DEADLINE_MILLIS)),
            relay_options: <PgConnectOptions as std::str::FromStr>::from_str(database_url)
                .ok()
                .map(Box::new),
            retained_receipt_publisher_pool: Arc::default(),
            _root_i_charge: None,
            staff_trust: Arc::default(),
        })
    }

    /// Gives one independently polled future its own holder retry identity. Work it spawns
    /// through this root inherits that identity, even when a listener polls many such futures.
    pub fn with_holder_owner<F: Future>(future: F) -> impl Future<Output = F::Output> {
        static NEXT_OWNER: AtomicU64 = AtomicU64::new(0);
        holder_queue::spawned_for(
            holder_queue::OwnerKey::Scoped(NEXT_OWNER.fetch_add(1, Ordering::Relaxed)),
            future,
        )
    }

    pub fn spawn_task<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        // Work spawned on an owner's behalf keeps that owner's place for the holder.
        self.spawn_on_runtime(foreground::inherit_operation(holder_queue::spawned_for(
            holder_queue::current_owner(),
            future,
        )))
    }

    fn spawn_on_runtime<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        // A root task issues its passes for the task that spawned it (LOGDBG-C).
        match holder_trace() {
            Some(trace) => self.spawn_untraced(HOLDER_TRACE.scope(trace, future)),
            None => self.spawn_untraced(future),
        }
    }

    fn spawn_untraced<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        match &self.runtime {
            RootRuntime::Dedicated(handle) => handle.spawn(future),
            #[cfg(any(test, feature = "test-support"))]
            RootRuntime::OwnedTestFixture { runtime, .. } => runtime.handle().spawn(future),
            #[cfg(any(test, feature = "test-support"))]
            RootRuntime::AmbientTestFixture { .. } => tokio::spawn(future),
        }
    }

    /// Record a genuine event that permits one later maintenance window.
    pub fn request_ready(&self) {
        self.ready_demand.store(true, Ordering::Release);
    }

    /// Observe a real ready holder before continuing a multi-pass owner operation.
    /// A completed pass can retire its holder while returning a valid result. Blind
    /// backoff cannot replenish that connection in an owner without a node pump.
    /// Reuse the root's coalesced, bounded maintenance window and observed pool
    /// return; this neither authorizes a semantic pass nor reserves the holder.
    pub async fn await_ready(&self) -> Result<(), DurabilityError> {
        if self.is_ready() {
            return Ok(());
        }
        self.request_ready();
        if self.maintain_ready_once().await? {
            Ok(())
        } else {
            Err(DurabilityError::RootUnavailable)
        }
    }

    /// Checkout only an already-idle holder. This method never establishes a connection.
    /// While an owner refused earlier still waits, a later owner is refused too, so the idle
    /// holder goes to the oldest waiting owner (see [`HolderWaiter`]).
    /// A scheduled owner instead observes the bounded background preference policy.
    #[track_caller]
    pub fn try_acquire_ready(&self) -> Result<DurabilityHolder, DurabilityError> {
        self.try_checkout_ready(
            std::panic::Location::caller(),
            TokioInstant::now() + ROOT_RECOVERY_WINDOW,
            false,
        )
    }

    fn try_checkout_ready(
        &self,
        caller: Site,
        deadline: TokioInstant,
        semantic: bool,
    ) -> Result<DurabilityHolder, DurabilityError> {
        if holder_queue::is_background() {
            return self.try_acquire_background_ready(caller, deadline, semantic);
        }
        let owner = holder_queue::current_owner();
        let now = Instant::now();
        let mut queue = self
            .holder_queue
            .lock()
            .map_err(|_| DurabilityError::RootUnavailable)?;
        if queue.turn(owner, now) != Turn::Kept
            && let Some(holder) = PassOwner::checkout_ready(self, caller, deadline, semantic)
        {
            queue.served(owner);
            return Ok(holder);
        }
        let kept = self.pool.num_idle() > 0;
        queue.refused(owner, now);
        drop(queue);
        // A holder kept idle for an older owner needs no recovery.
        if !kept {
            self.request_ready();
        }
        Err(DurabilityError::RootUnavailable)
    }

    /// The checked-out semantic pass's own deadline, including its observed return.
    /// An idle holder or raw checkout has no semantic-pass deadline to wait for.
    pub fn checked_out_pass_deadline(&self) -> Option<TokioInstant> {
        let owner = self.holder_owner.lock().ok()?;
        if self.is_ready() {
            return None;
        }
        owner.and_then(|(_, _, deadline, _)| deadline)
    }

    /// Takes the current owner's place in the holder queue after a refused checkout that it
    /// retries. `None` when the queue is full, or an outer retry of the same owner already
    /// holds the place.
    pub fn holder_waiter(&self) -> Option<HolderWaiter> {
        if holder_queue::is_background() {
            return None;
        }
        HolderWaiter::enqueue(&self.holder_queue, &self.holder_returned)
    }

    /// Wait for an admission checkout that already failed. A release that raced
    /// the failed attempt is immediately usable. The caller keeps its ticket
    /// live under the shared join deadline while it waits.
    pub async fn wait_join_holder_turn(&self, deadline: TokioInstant) -> bool {
        loop {
            let mut returned = std::pin::pin!(self.holder_returned.notified());
            returned.as_mut().enable();
            let now = TokioInstant::now();
            if self.pool.size() == 0 || now >= deadline {
                return false;
            }
            if self.is_ready() && self.holder_turn() != Turn::Kept {
                return true;
            }
            let poll = (now + HOLDER_RETURN_POLL).min(deadline);
            let _ = tokio::time::timeout_at(poll, returned).await;
        }
    }

    /// Waits for the retry of a step that found the holder busy, for an owner holding a
    /// [`HolderWaiter`]. When the holder is idle and this owner is the oldest refused owner
    /// still waiting, the retry starts at once; later owners are refused meanwhile, so it takes
    /// the holder ahead of them however slow its path back to the checkout is. A holder checked
    /// out, or kept idle for an older owner, is waited for; once it is free without being this
    /// owner's turn, the retry starts no earlier than `earliest`. An idle holder
    /// that this owner does not wait for, before any wait, means the step failed for another
    /// reason: the retry then waits until `latest`, as a plain backoff would. Every retry starts by `latest`.
    /// Returns `false` at once when the root has no live holder, which only maintenance
    /// re-establishes.
    pub async fn wait_holder_turn(
        &self,
        earliest: tokio::time::Instant,
        latest: tokio::time::Instant,
    ) -> bool {
        let mut waited = false;
        loop {
            let mut returned = std::pin::pin!(self.holder_returned.notified());
            returned.as_mut().enable();
            if self.pool.size() == 0 {
                return false;
            }
            if self.is_ready() {
                match self.holder_turn() {
                    Turn::Mine => return true,
                    Turn::Free => {
                        let retry_at = if waited { earliest.min(latest) } else { latest };
                        tokio::time::sleep_until(retry_at).await;
                        return true;
                    }
                    Turn::Kept => {}
                }
            }
            // Check expiry of abandoned FIFO tickets and SQLx idle maintenance on the poll.
            let poll = (tokio::time::Instant::now() + HOLDER_RETURN_POLL).min(latest);
            if tokio::time::timeout_at(poll, returned).await.is_err()
                && tokio::time::Instant::now() >= latest
            {
                return true;
            }
            waited = true;
        }
    }

    fn holder_turn(&self) -> Turn {
        let owner = holder_queue::current_owner();
        self.holder_queue
            .lock()
            .map_or(Turn::Kept, |queue| queue.turn(owner, Instant::now()))
    }

    /// Consume at most one coalesced demand and run one bounded maintenance window.
    ///
    /// A failed window does not re-arm itself. A demand arriving while this window
    /// is running remains recorded and may authorize one later call.
    pub async fn maintain_ready_once(&self) -> Result<bool, DurabilityError> {
        match &self.runtime {
            RootRuntime::Dedicated(_) => {
                let root = self.clone();
                await_root_task(
                    self.spawn_task(async move { root.maintain_ready_once_inner().await }),
                )
                .await
            }
            #[cfg(any(test, feature = "test-support"))]
            RootRuntime::OwnedTestFixture { .. } => {
                let root = self.clone();
                await_root_task(
                    self.spawn_task(async move { root.maintain_ready_once_inner().await }),
                )
                .await
            }
            #[cfg(any(test, feature = "test-support"))]
            RootRuntime::AmbientTestFixture { .. } => self.maintain_ready_once_inner().await,
        }
    }

    async fn maintain_ready_once_inner(&self) -> Result<bool, DurabilityError> {
        let _maintenance = self.maintenance.lock().await;
        if !self.ready_demand.swap(false, Ordering::AcqRel) {
            return Ok(self.pool.num_idle() > 0);
        }

        let deadline = Instant::now() + ROOT_RECOVERY_WINDOW;
        // NBHOG-2: a live holder that a pass has checked out needs no re-establishment.
        // Waiting for it in `acquire()` would queue on the pool's fair semaphore: every
        // non-blocking `try_acquire_ready` then fails until this window has taken the returned
        // holder for its schema check, so each refused checkout, which re-arms the demand,
        // starves the next one. Wait for the return without queueing, then take it as before.
        while self.pool.size() > 0 && self.pool.num_idle() == 0 {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.report_stuck_holder();
                return Err(DurabilityError::RootUnavailable);
            }
            let _ = tokio::time::timeout(
                remaining.min(HOLDER_RETURN_POLL),
                self.holder_returned.notified(),
            )
            .await;
        }
        // A live holder that is idle again needs no re-establishment, so it gets no schema
        // check either: taking it here would only hand the returned holder to this window
        // instead of the owner whose refused checkout raised the demand. Under steady use every
        // refusal did so, and that owner then lost the holder on each return.
        if self.pool.size() > 0 {
            return Ok(true);
        }
        let mut owner = PassOwner::checked_out(
            &self.holder_owner,
            std::panic::Location::caller(),
            Instant::now(),
            TokioInstant::from_std(deadline),
        );
        owner.finished = true;
        owner.running = true;
        let mut release = HolderRelease::new(self, Some(owner));
        let remaining = deadline.saturating_duration_since(Instant::now());
        let holder = tokio::time::timeout(remaining, self.pool.acquire())
            .await
            .map_err(|_| DurabilityError::RootUnavailable)??;
        let mut holder = DurabilityHolder::new(
            self,
            holder,
            release.owner.take().expect("maintenance owner"),
        );

        let remaining = deadline.saturating_duration_since(Instant::now());
        let compatibility =
            match tokio::time::timeout(remaining, schema::inspect_connection(holder.pool_connection())).await {
                Ok(Ok(compatibility)) => compatibility,
                Ok(Err(error)) => {
                    holder.retire();
                    return Err(error);
                }
                Err(_) => {
                    holder.retire();
                    return Err(DurabilityError::RootUnavailable);
                }
            };
        if compatibility != SchemaCompatibility::Compatible {
            holder.retire();
            return Err(DurabilityError::SchemaIncompatible(compatibility));
        }

        holder.owner.as_mut().expect("maintenance owner").running = false;
        match holder.return_to_pool_observed_until(deadline).await {
            PoolConnectionReturnDisposition::ReturnedToIdle => {
                eprintln!("DURABILITY_ROOT_REESTABLISHED");
                Ok(true)
            }
            PoolConnectionReturnDisposition::RetiredClosed
            | PoolConnectionReturnDisposition::NoEvidence => Err(DurabilityError::RootUnavailable),
        }
    }

    /// Names the pass that kept the holder through a whole recovery window (NBDIAG-4).
    fn report_stuck_holder(&self) {
        let owner = self.holder_owner.lock().ok().and_then(|owner| *owner);
        // The text lines stay until node boot's run.sh selects the event instead (LOGDBG-C).
        match owner {
            Some((caller, since, ..)) => eprintln!(
                "DURABILITY_HOLDER_STUCK caller={caller} held_ms={}",
                since.elapsed().as_millis()
            ),
            None => eprintln!("DURABILITY_HOLDER_STUCK caller=none"),
        }
        let trace = owner.and_then(|(.., trace)| trace).map(format_trace);
        let mut line = holder_stuck_line(owner.map(|(caller, since, ..)| (caller, since.elapsed())));
        if let Some(trace) = trace.as_deref() {
            line = line.trace(trace);
        }
        oteryn_error_codes::emit(DIAGNOSTIC_PROCESS, &line);
    }

    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.pool.num_idle() > 0
    }

    /// Report the holder at a failed wait, even when no checkout was attempted (for
    /// example a snapshot blocked on a runtime lock). The trace belongs to the waiter.
    pub fn report_holder_wait_timeout(
        &self,
        phase: &'static str,
        cause: &'static str,
    ) -> Option<&'static std::panic::Location<'static>> {
        use oteryn_error_codes::{Level, Line};
        self.report_join_holder(Line::new(Level::Warn, "durability", "holder_wait_timeout"), phase, cause)
    }

    /// Record the owner which a join is waiting for, including short holds.
    pub fn report_join_holder_wait(&self, phase: &'static str) {
        use oteryn_error_codes::{Level, Line};
        let _ = self.report_join_holder(Line::new(Level::Warn, "durability", "holder_wait_begin"), phase, "holder_busy");
    }

    fn report_join_holder(
        &self,
        line: oteryn_error_codes::Line<'_>,
        phase: &'static str,
        cause: &'static str,
    ) -> Option<Site> {
        use oteryn_error_codes::FieldValue;

        // Checkout and owner publication use this same lock.
        let current = self.holder_owner.lock();
        let (state, owner) = if self.is_ready() {
            ("idle", None)
        } else if let Some(owner) = current.as_deref().ok().and_then(|slot| *slot) {
            ("checked_out", Some(owner))
        } else if self.pool.size() == 0 {
            ("retired", None)
        } else {
            // SQLx's idle reaper can briefly float an idle connection for its
            // lifetime check. All application checkouts have an owner above.
            ("pool_maintenance", None)
        };
        drop(current);
        let owner_trace = owner.and_then(|(.., trace)| trace).map(format_trace);
        let trace = holder_trace().map(format_trace);
        let mut line = line.field("phase", FieldValue::Token(phase))
            .field("cause", FieldValue::Token(cause))
            .field("state", FieldValue::Token(state));
        if let Some((site, since, ..)) = owner {
            line = line
                .field("owner", FieldValue::Owned(site.to_string()))
                .field("held_ms", millis(since.elapsed()));
        }
        if let Some(owner_trace) = owner_trace.as_deref() {
            line = line.field("owner_trace", FieldValue::Token(owner_trace));
        }
        if let Some(trace) = trace.as_deref() {
            line = line.trace(trace);
        }
        oteryn_error_codes::emit(DIAGNOSTIC_PROCESS, &line);
        owner.map(|(site, ..)| site)
    }

    /// Site and elapsed hold time for the current checkout.
    pub fn checked_out_semantic_pass(&self) -> Option<(&'static std::panic::Location<'static>, Duration)> {
        let owner = self.holder_owner.lock().ok()?;
        owner.filter(|_| !self.is_ready()).map(|(site, since, ..)| (site, since.elapsed()))
    }

    /// Call site of the current root checkout, if one is active.
    pub fn checked_out_pass_site(&self) -> Option<&'static std::panic::Location<'static>> {
        let owner = self.holder_owner.lock().ok()?;
        owner.filter(|_| !self.is_ready()).map(|(site, ..)| site)
    }

    /// A readiness hint for a background retry outside its previous operation grant.
    /// The checkout still arbitrates priority and readiness together.
    pub fn background_holder_ready(&self) -> bool {
        let now = Instant::now();
        self.is_ready()
            && self.holder_priority.background_can_attempt(now)
            && self.holder_queue.lock().is_ok_and(|queue| !queue.join_waiting(now))
    }

    /// Subscribe before checking readiness. Returns published with `notify_waiters`
    /// are observable from creation of the future, before its first poll.
    pub fn holder_return_notification(&self) -> impl Future<Output = ()> + '_ {
        self.holder_returned.notified()
    }

    /// Waits for the retry of a step that found the holder busy (NODEBOOT-1). The retry starts
    /// as soon as the holder is returned to idle, but not before `earliest`, and no later than
    /// `latest`. A holder idle already means the step failed for another reason: the retry then
    /// waits until `latest`, as a plain backoff would. A caller polling the non-blocking holder
    /// on a fixed backoff instead loses it to whichever background pass takes it first while it
    /// sleeps. The wait checks nothing out and never establishes a connection, so a retry that
    /// still finds no idle holder fails closed exactly as before.
    pub async fn wait_holder_retry(
        &self,
        earliest: tokio::time::Instant,
        latest: tokio::time::Instant,
    ) {
        let mut returned = std::pin::pin!(self.holder_returned.notified());
        returned.as_mut().enable();
        if self.is_ready() {
            tokio::time::sleep_until(latest).await;
            return;
        }
        if tokio::time::timeout_at(latest, returned).await.is_ok()
            && tokio::time::Instant::now() < earliest
        {
            tokio::time::sleep_until(earliest.min(latest)).await;
        }
    }

    #[must_use]
    pub fn has_ready_demand(&self) -> bool {
        self.ready_demand.load(Ordering::Acquire)
    }

    /// Stable identity of this root shared by all of its clones.
    pub fn root_identity(&self) -> usize {
        Arc::as_ptr(&self.maintenance) as usize
    }

    /// Liveness of this root's identity; it expires only when every clone of
    /// the root is gone, so a reused identity is never mistaken for this root.
    pub fn root_liveness(&self) -> std::sync::Weak<dyn std::any::Any + Send + Sync> {
        let liveness: Arc<dyn std::any::Any + Send + Sync> = self.maintenance.clone();
        Arc::downgrade(&liveness)
    }

    /// Run the semantic passes issued while the returned guard lives under `deadline`,
    /// bounded to `DB_PASS_DEADLINE..=MAX_BOOT_PASS_DEADLINE`. Only the sequential boot
    /// steps take it, before the node serves, so no gameplay pass runs under it; the
    /// PostgreSQL transaction, statement and lock timeouts follow the same deadline.
    pub fn boot_pass_deadline(&self, deadline: Duration) -> BootPassDeadline {
        let bounded = deadline.clamp(DB_PASS_DEADLINE, Self::MAX_BOOT_PASS_DEADLINE);
        let millis = u64::try_from(bounded.as_millis()).unwrap_or(DB_PASS_DEADLINE_MILLIS);
        self.pass_deadline_millis.store(millis, Ordering::Release);
        BootPassDeadline {
            pass_deadline_millis: Arc::clone(&self.pass_deadline_millis),
        }
    }

    fn pass_deadline(&self) -> Duration {
        Duration::from_millis(self.pass_deadline_millis.load(Ordering::Acquire))
    }

    /// Give a foreground owner a bounded preference over scheduled background passes.
    /// Keep this guard across holder waits and all passes of that owner operation.
    pub fn foreground_demand(&self) -> Result<ForegroundDemand, DurabilityError> {
        self.holder_priority
            .foreground(Instant::now(), ROOT_RECOVERY_WINDOW)
            .map(|demand| ForegroundDemand {
                _demand: demand,
                _root_i_charge: self._root_i_charge.clone(),
            })
            .ok_or(DurabilityError::RootUnavailable)
    }

    /// A scheduled pass yields to waiting foreground work without creating a
    /// connection or a maintenance demand. A real ready miss keeps its old demand.
    #[track_caller]
    pub fn try_issue_background_semantic_pass(&self) -> Result<IssuedSemanticPass, DurabilityError> {
        let caller = std::panic::Location::caller();
        let deadline = TokioInstant::now() + self.pass_deadline();
        let holder = self.try_acquire_background_ready(caller, deadline, true).inspect_err(|_| {
            record_holder_usage(Some(caller), None);
        })?;
        Ok(IssuedSemanticPass { holder, deadline })
    }

    fn try_acquire_background_ready(
        &self,
        caller: Site,
        deadline: TokioInstant,
        semantic: bool,
    ) -> Result<DurabilityHolder, DurabilityError> {
        self.holder_priority
            .background(Instant::now(), ROOT_RECOVERY_WINDOW, || {
                let queue = self.holder_queue.lock().ok()?;
                if queue.join_waiting(Instant::now()) {
                    return None;
                }
                let holder = PassOwner::checkout_ready(self, caller, deadline, semantic);
                if holder.is_none() {
                    self.request_ready();
                }
                holder
            })
            .ok_or(DurabilityError::RootUnavailable)
    }

    #[track_caller]
    pub fn try_issue_semantic_pass(&self) -> Result<IssuedSemanticPass, DurabilityError> {
        self.try_issue_semantic_pass_by(TokioInstant::now() + self.pass_deadline())
    }

    /// Issue a semantic pass no later than the earlier of its normal and outer deadlines.
    #[track_caller]
    pub fn try_issue_semantic_pass_by(
        &self,
        deadline: TokioInstant,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        let caller = std::panic::Location::caller();
        let now = TokioInstant::now();
        if deadline <= now {
            return Err(DurabilityError::RootPassDeadlineExceeded);
        }
        let deadline = bounded_pass_deadline(now, self.pass_deadline(), deadline);
        let holder = self.try_checkout_ready(caller, deadline, true).inspect_err(|_| {
            record_refused_checkout(&self.holder_owner, caller);
        })?;
        Ok(IssuedSemanticPass { holder, deadline })
    }

}

async fn observe_receipt_probe<T>(
    operation: Option<&'static str>,
    wait_on: &'static str,
    deadline: TokioInstant,
    work: impl std::future::Future<Output = Result<T, sqlx::Error>>,
) -> Result<Result<T, sqlx::Error>, tokio::time::error::Elapsed> {
    let started = TokioInstant::now();
    let result = tokio::time::timeout_at(deadline, work).await;
    if let Some(operation) = operation {
        use oteryn_error_codes::{FieldValue, Level, Line};
        let outcome = match &result {
            Ok(Ok(_)) => "completed",
            Ok(Err(sqlx::Error::PoolTimedOut)) | Err(_) => "deadline",
            Ok(Err(_)) => "unavailable",
        };
        let line = Line::new(Level::Info, "durability", "receipt_probe_wait")
            .field("operation", FieldValue::Token(operation))
            .field("wait_on", FieldValue::Token(wait_on))
            .field("outcome", FieldValue::Token(outcome))
            .field("elapsed_ms", FieldValue::U64(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)));
        oteryn_error_codes::emit(DIAGNOSTIC_PROCESS, &line);
    }
    result
}

/// The earlier of the ordinary pass deadline from `now` and an outer `budget`.
fn bounded_pass_deadline(now: TokioInstant, pass: Duration, budget: TokioInstant) -> TokioInstant {
    (now + pass).min(budget)
}

pub async fn await_root_task<T>(
    task: tokio::task::JoinHandle<Result<T, DurabilityError>>,
) -> Result<T, DurabilityError>
where
    T: Send + 'static,
{
    match task.await {
        Ok(result) => result,
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        Err(_) => Err(DurabilityError::RootTaskFailed),
    }
}

pub struct IssuedSemanticPass {
    holder: DurabilityHolder,
    deadline: TokioInstant,
}

impl IssuedSemanticPass {
    pub async fn run<T, F>(self, operation: F) -> Result<T, DurabilityError>
    where
        T: Send,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>>
            + Send,
    {
        let mut context = ();
        self.run_with_context(&mut context, move |holder, deadline, _| {
            operation(holder, deadline)
        })
        .await
    }

    /// Keep borrowed real owner context scoped to this existing bounded pass.
    /// The context is an input borrow, not a captured 'static controller or a
    /// copied authority. Holder acquisition, deadline, unknown-COMMIT handling
    /// and observed pool return are exactly the ordinary semantic-pass path.
    pub async fn run_with_context<T, C, F>(
        mut self,
        context: &mut C,
        operation: F,
    ) -> Result<T, DurabilityError>
    where
        T: Send,
        C: Send,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
                &'a mut C,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>>
            + Send,
    {
        let owner = self.holder.owner.as_mut().expect("semantic pass owner");
        owner.running = true;
        let result = match tokio::time::timeout_at(
            self.deadline,
            operation(self.holder.pool_connection(), self.deadline, context),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err(DurabilityError::RootPassDeadlineExceeded),
        };
        let owner = self.holder.owner.as_mut().expect("semantic pass owner");
        owner.running = false;
        owner.finished = true;

        let held = owner.issued.elapsed();
        let deadline_exceeded = matches!(&result, Err(DurabilityError::RootPassDeadlineExceeded));
        if deadline_exceeded || held >= SLOW_PASS_REPORT {
            // The text line stays until node boot's run.sh selects the event instead (LOGDBG-C).
            eprintln!(
                "DURABILITY_PASS_SLOW caller={} held_ms={} deadline_exceeded={deadline_exceeded}",
                owner.caller,
                held.as_millis(),
            );
            owner.emit(pass_slow_line(owner.caller, held, deadline_exceeded));
        }

        if matches!(&result, Err(DurabilityError::CommitOutcomeUnknown)) {
            eprintln!(
                "DURABILITY_PASS_RETIRED caller={} reason=commit_outcome_unknown",
                owner.caller
            );
            self.holder.retire();
            return result;
        }

        // SQLx takes a system-clock deadline, so transfer only the remaining budget.
        let release_deadline = Instant::now()
            + self.deadline.saturating_duration_since(TokioInstant::now());
        let caller = owner.caller;
        match self.holder.return_to_pool_observed_until(release_deadline).await {
            PoolConnectionReturnDisposition::ReturnedToIdle => result,
            PoolConnectionReturnDisposition::RetiredClosed => {
                eprintln!(
                    "DURABILITY_PASS_RETIRED caller={} reason=closed",
                    caller
                );
                result
            }
            PoolConnectionReturnDisposition::NoEvidence => {
                eprintln!(
                    "DURABILITY_PASS_RETIRED caller={} reason=no_evidence",
                    caller
                );
                Err(DurabilityError::InvalidStoredState)
            }
        }
    }
}

pub async fn begin_semantic_transaction<'a>(
    holder: &'a mut PoolConnection<Postgres>,
    deadline: TokioInstant,
) -> Result<Transaction<'a, Postgres>, DurabilityError> {
    begin_transaction(holder, deadline, None).await
}

/// Scheduled owners can defer on a contended PostgreSQL lock and free the holder
/// for admission. The same transaction keeps its ordinary budget on a player turn.
pub(super) async fn begin_background_sensitive_transaction<'a>(
    holder: &'a mut PoolConnection<Postgres>,
    deadline: TokioInstant,
) -> Result<Transaction<'a, Postgres>, DurabilityError> {
    let begin = begin_semantic_transaction(holder, deadline);
    if is_background_holder() {
        PERIODIC_LOCK_BUDGET.scope((), begin).await
    } else {
        begin.await
    }
}

pub(super) fn is_background_holder() -> bool {
    holder_queue::is_background()
}

/// Advisory observations use one consistent snapshot and cannot acquire mutation locks.
pub(super) async fn begin_observation_transaction<'a>(
    holder: &'a mut PoolConnection<Postgres>,
    deadline: TokioInstant,
) -> Result<Transaction<'a, Postgres>, DurabilityError> {
    begin_transaction(
        holder,
        deadline,
        Some("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY"),
    )
    .await
}

/// Repeatable observation that can call a native access function taking row locks.
pub(super) async fn begin_locking_observation_transaction<'a>(
    holder: &'a mut PoolConnection<Postgres>,
    deadline: TokioInstant,
) -> Result<Transaction<'a, Postgres>, DurabilityError> {
    let mut tx = begin_transaction(
        holder,
        deadline,
        Some("BEGIN ISOLATION LEVEL REPEATABLE READ"),
    )
    .await?;
    bound_periodic_lock_wait(&mut tx).await?;
    Ok(tx)
}

/// PostgreSQL's smallest nonzero lock timeout also covers locks acquired inside
/// security-definer functions and triggers, where callers cannot append NOWAIT.
pub(super) async fn bound_periodic_lock_wait(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<(), DurabilityError> {
    sqlx::query("SET LOCAL lock_timeout = '1ms'")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn begin_transaction<'a>(
    holder: &'a mut PoolConnection<Postgres>,
    deadline: TokioInstant,
    begin_sql: Option<&'static str>,
) -> Result<Transaction<'a, Postgres>, DurabilityError> {
    let mut span = oteryn_error_codes::Span::start(
        oteryn_error_codes::Level::Debug,
        "durability",
        "db_tx",
        None,
    )
    .slow_after(Duration::from_millis(250));
    span.field("operation", "begin");
    span.field("attempts", 1_u64);
    let started = Instant::now();
    let result = async {
        let remaining = deadline.saturating_duration_since(TokioInstant::now());
        if remaining.is_zero() {
            return Err(DurabilityError::RootPassDeadlineExceeded);
        }

        let mut transaction = tokio::time::timeout_at(deadline, async {
            if let Some(sql) = begin_sql {
                sqlx::Connection::begin_with(&mut **holder, sql).await
            } else {
                holder.begin().await
            }
        })
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;

        let remaining = deadline.saturating_duration_since(TokioInstant::now());
        if remaining.is_zero() {
            return Err(DurabilityError::RootPassDeadlineExceeded);
        }
        let millis = u64::try_from(remaining.as_millis().max(1))
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?;
        let timeout_value = format!("{millis}ms");
        let lock_timeout = if PERIODIC_LOCK_BUDGET.try_with(|()| ()).is_ok() {
            "1ms"
        } else {
            &timeout_value
        };
        tokio::time::timeout_at(
            deadline,
            sqlx::query(
                "SELECT set_config('transaction_timeout', $1, true), \
                 set_config('statement_timeout', $1, true), \
                 set_config('lock_timeout', $2, true)",
            )
            .bind(&timeout_value)
            .bind(lock_timeout)
            .execute(&mut *transaction),
        )
        .await
        .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        Ok(transaction)
    }
    .await;
    oteryn_error_codes::metrics::Registry::global()
        .histogram("durability_write_ms", &[])
        .observe(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
    span.set_outcome(if result.is_ok() { "ok" } else { "failed" });
    if result.is_err() {
        span.set_code(DB_TRANSACTION_FAILED);
    }
    result
}

/// The opener of every transaction that can insert a type-2 audit event (GOLD-FEE-ACT-PACKET-1
/// §1.4): [`begin_semantic_transaction`], then the shared activation fence and the activation
/// read as its first statements, bounded by the same deadline settings.
pub async fn begin_type2_transaction<'a>(
    holder: &'a mut PoolConnection<Postgres>,
    deadline: TokioInstant,
) -> Result<Type2Transaction<'a>, DurabilityError> {
    let transaction = begin_semantic_transaction(holder, deadline).await?;
    let remaining = deadline.saturating_duration_since(TokioInstant::now());
    if remaining.is_zero() {
        return Err(DurabilityError::RootPassDeadlineExceeded);
    }
    Ok(
        tokio::time::timeout_at(deadline, Type2Transaction::open(transaction))
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??,
    )
}

pub async fn commit_semantic_transaction(
    transaction: Transaction<'_, Postgres>,
    deadline: TokioInstant,
) -> Result<(), DurabilityError> {
    commit_semantic_transaction_by(deadline, || commit_transaction(transaction)).await
}

/// Finish a pass that did not mutate durable state. This also permits reads that
/// take locks and therefore cannot use a PostgreSQL READ ONLY transaction.
pub(super) async fn commit_semantic_read(
    transaction: Transaction<'_, Postgres>,
    deadline: TokioInstant,
) -> Result<(), DurabilityError> {
    match commit_semantic_transaction(transaction, deadline).await {
        Err(DurabilityError::CommitOutcomeUnknown | DurabilityError::CommitTransactionTimeout) => {
            Err(DurabilityError::RootUnavailable)
        }
        result => result,
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static STALL_COMMIT_RESPONSE: std::cell::Cell<bool>;
}

/// Withhold a successful COMMIT response until the pass deadline cancels it.
/// The flag reports whether the operation reached the injected stall.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_stalled_commit_response<F: Future>(operation: F) -> (F::Output, bool) {
    STALL_COMMIT_RESPONSE
        .scope(std::cell::Cell::new(false), async {
            let result = operation.await;
            (result, STALL_COMMIT_RESPONSE.with(std::cell::Cell::get))
        })
        .await
}

async fn commit_transaction(transaction: Transaction<'_, Postgres>) -> Result<(), sqlx::Error> {
    transaction.commit().await?;
    #[cfg(any(test, feature = "test-support"))]
    if STALL_COMMIT_RESPONSE.try_with(|reached| reached.set(true)).is_ok() {
        std::future::pending::<()>().await;
    }
    Ok(())
}

async fn commit_semantic_transaction_by<F, Fut>(
    deadline: TokioInstant,
    commit: F,
) -> Result<(), DurabilityError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<(), sqlx::Error>>,
{
    let remaining = deadline.saturating_duration_since(TokioInstant::now());
    if remaining.is_zero() {
        return Err(DurabilityError::RootPassDeadlineExceeded);
    }

    // The outer pass polls its operation before its timer. Using the same
    // absolute deadline lets the COMMIT classify its own timeout first.
    match tokio::time::timeout_at(deadline, commit()).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(DurabilityError::from_commit_error(error)),
        Err(_) => Err(DurabilityError::CommitOutcomeUnknown),
    }
}

pub async fn connect(database_url: &str, max_connections: u32) -> Result<PgPool, DurabilityError> {
    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(CONNECT_TIMEOUT)
        .connect(database_url)
        .await
        .map_err(DurabilityError::from)?;
    oteryn_error_codes::emit(
        DIAGNOSTIC_PROCESS,
        &oteryn_error_codes::Line::new(oteryn_error_codes::Level::Info, "durability", "db_pool")
            .field(
                "size",
                oteryn_error_codes::FieldValue::U64(u64::from(pool.size())),
            )
            .field(
                "idle",
                oteryn_error_codes::FieldValue::U64(pool.num_idle() as u64),
            )
            .field(
                "max",
                oteryn_error_codes::FieldValue::U64(u64::from(max_connections)),
            ),
    );
    Ok(pool)
}

#[cfg(test)]
#[path = "db_holder_wait_tests.rs"]
mod holder_wait_tests;

#[cfg(test)]
#[path = "db_wp3_root_contract_tests.rs"]
mod wp3_root_contract_tests;

#[cfg(test)]
#[path = "db_runtime_scope_identity_red_tests.rs"]
mod runtime_scope_identity_red_tests;

/// Conservative first implementation: all journal writers and row-locking
/// readers serialize before any semantic clock sample. EXCLUSIVE still permits
/// ordinary snapshot readers. This intentionally makes no concurrency claim.
pub(super) async fn lock_admission_domain(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    record: &crate::foundation::ReconnectDurabilityRecordV1,
) -> Result<(), DurabilityError> {
    lock_admission_relations(transaction).await?;
    let identity = record.identity();
    let mut keys = vec![
        (
            b"account".as_slice(),
            identity.account_id().as_bytes().to_vec(),
        ),
        (
            b"character".as_slice(),
            identity.character_id().as_bytes().to_vec(),
        ),
        (
            b"session".as_slice(),
            identity.game_session_id().as_bytes().to_vec(),
        ),
        (
            b"transport".as_slice(),
            record.connection().transport_ref().to_bytes().to_vec(),
        ),
        (
            b"attempt".as_slice(),
            [
                identity.game_session_id().as_bytes().as_slice(),
                &identity.reconnect_attempt_ref().to_be_bytes(),
            ]
            .concat(),
        ),
        (
            b"epoch".as_slice(),
            [
                identity.character_id().as_bytes().as_slice(),
                &record.continuity().control_loss_epoch().get().to_be_bytes(),
            ]
            .concat(),
        ),
    ];
    let mut scope = super::admission_authority_guards::Writer::new(33);
    super::admission_authority_guards::write_scope(&mut scope, identity.runtime_scope())?;
    keys.push((b"runtime".as_slice(), scope.bytes));
    if let crate::foundation::ReconnectProofV1::ReauthenticatedRecovery {
        recovery_grant_nonce,
        ..
    } = record.proof()
    {
        keys.push((b"recovery-nonce".as_slice(), recovery_grant_nonce.to_vec()));
    }
    // Stable FNV-1a only chooses serialization buckets. Hash collisions may
    // over-serialize; complete typed identities remain mandatory SQL predicates.
    let mut physical: Vec<i64> = keys
        .into_iter()
        .map(|(domain, key)| {
            let mut hash = 0xcbf2_9ce4_8422_2325_u64;
            for byte in b"oteryn-admission-v1"
                .iter()
                .chain(domain)
                .chain([0].iter())
                .chain(&key)
            {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            i64::from_be_bytes(hash.to_be_bytes())
        })
        .collect();
    physical.sort_unstable();
    physical.dedup();
    for key in physical {
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(key)
            .execute(&mut **transaction)
            .await?;
    }
    Ok(())
}

/// Shared strongest relation fence, acquired before domain keys and semantic time.
///
/// One statement: PostgreSQL takes the listed locks one by one in the listed (lexical)
/// order, so the order and mode are those of one statement per relation, without one holder
/// round trip per relation (RC5: these were 44% of all statements).
pub(super) async fn lock_admission_relations(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<(), DurabilityError> {
    // Lexical order, complete current ledger. Immediate FK/unique/index work on
    // these relations cannot introduce a new competing writer/row lock after L.
    sqlx::query(ADMISSION_RELATIONS_LOCK)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// The same fence for an advisory read which can be retried on the next tick.
pub(super) async fn try_lock_admission_relations(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<(), DurabilityError> {
    // Both parts are fixed SQL; no caller input enters the lock statement.
    sqlx::query(sqlx::AssertSqlSafe(format!("{ADMISSION_RELATIONS_LOCK} NOWAIT")))
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// The admission relations in lexical order, locked by [`lock_admission_relations`].
const ADMISSION_RELATIONS_LOCK: &str = "LOCK TABLE \
     game_durability_admission_account_guards, \
     game_durability_admission_character_guards, \
     game_durability_admission_guard_history, \
     game_durability_admission_lifecycle_receipts, \
     game_durability_admission_runtime_guards, \
     game_durability_admission_signing_trust_guards, \
     game_durability_control_loss_continuity, \
     game_durability_executor_custody, \
     game_durability_fresh_admission_receipts, \
     game_durability_reconnect_attempts, \
     game_durability_reconnect_pending_commands, \
     game_durability_reconnect_sessions, \
     game_durability_recovery_grant_consumptions, \
     game_durability_session_replacements, \
     game_durability_session_use_ledgers, \
     game_durability_session_use_memberships, \
     game_durability_transport_ref_reservations \
     IN EXCLUSIVE MODE";
