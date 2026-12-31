use crate::durability::DurabilityError;
use crate::durability::channel_batch::GroupLimits;
use crate::durability::item_mint_audit::Type2Transaction;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sqlx::pool::{PoolConnection, PoolConnectionReturnDisposition};
use sqlx::postgres::{
    BudgetError, PgAuthenticationPolicy, PgConnectOptions, PgPoolOptions, PgSslMode, Postgres,
    ResourceBudget,
};
use sqlx::{Connection, PgPool, Transaction};
use std::fmt::{self, Write as _};
use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio::time::Instant as TokioInstant;

mod channel_save;
mod foreground;
pub(super) mod holder_metrics;
use holder_metrics::{Hold, Refusal, Tag};
pub fn report_holder_tag_summary() {
    holder_metrics::summarize();
}
mod holder_queue;
mod holder_recovery;
mod metrics;
mod owner_places;
pub(super) mod pass_locks;
pub(super) mod publisher_pass;
#[cfg(any(test, feature = "test-support"))]
mod quest_clock;
mod read_pool;
mod ready_admission;
mod slot_fence;
mod write_figures;
mod write_lanes;

pub use channel_save::{ChannelSaveFuture, ChannelSaveKeys, ChannelSaveOutcome};
use foreground::HolderPriority;
pub use holder_queue::{HolderPlace, HolderWaiter};
use holder_queue::{HolderQueue, Turn};
use holder_recovery::{HolderRecovery, RecoveryWorker};
pub use metrics::HolderPoolMetrics;
pub use owner_places::OwnerPlace;
use owner_places::OwnerPlaces;
pub use read_pool::MAX_READ_CONNECTIONS;
use slot_fence::SlotFence;
pub use slot_fence::SlotMember;
pub(super) use write_figures::refused as note_refused_by_server;
pub use write_figures::{Spread, WriteCounts, WriteFigures};
pub(super) use write_lanes::LaneUse;
pub use write_lanes::MAX_WRITE_CONNECTIONS;
use write_lanes::{LanePass, WriteLanes};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const DB_TRANSACTION_FAILED: oteryn_error_codes::ErrorCode = oteryn_error_codes::ErrorCode::new(
    3012,
    "DURABILITY_TRANSACTION_FAILED",
    oteryn_error_codes::Category::InternalUnavailable,
    oteryn_error_codes::Progression::Retryable,
);
/// A pass runs short, bounded statements. PostgreSQL may compile the first execution of
/// one for longer than the whole pass deadline.
const JIT_OFF: (&str, &str) = ("jit", "off");
const DB_PASS_DEADLINE_MILLIS: u64 = 2_000;
pub const DB_PASS_DEADLINE: Duration = Duration::from_millis(DB_PASS_DEADLINE_MILLIS);
// The client stops waiting for a COMMIT this long before the pass deadline, where
// the transaction bound armed at BEGIN ends a blocked COMMIT on the server.
const COMMIT_SERVER_GRACE: Duration = Duration::from_millis(250);
// A pass at its deadline still gets this long to prove its holder idle on return; with no
// budget, a healthy holder is retired and the root must win its fence again before it is ready.
const HOLDER_RELEASE_FLOOR: Duration = Duration::from_millis(250);
pub const ROOT_RECOVERY_WINDOW: Duration = Duration::from_secs(5);
const HOLDER_IDLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const HOLDER_MAX_LIFETIME: Duration = Duration::from_secs(30 * 60);
// Two durability connections per node: one shared holder and one retained-receipt publisher,
// beside the configured read connections (`read_pool`).
// The separately configured CHAT-2B relay can open up to four chat connections.
const ROOT_HOLDER_CONNECTIONS: u32 = 1;
const RETAINED_RECEIPT_PUBLISHER_CONNECTIONS: u32 = 1;
/// How often waiting owners look again for an expired ticket or retired holder.
const HOLDER_RETURN_POLL: Duration = Duration::from_millis(10);
/// A semantic pass that keeps the single holder at least this long is reported on stderr
/// (NBDIAG-3): every other owner's non-blocking checkout fails meanwhile.
const SLOW_PASS_REPORT: Duration = Duration::from_millis(1_000);

/// Diagnostic identity of one checkout, including maintenance and pool cleanup.
#[derive(Clone, Copy)]
struct HolderOwner {
    generations: (Option<u64>, Option<u64>),
    id: u64,
    key: holder_queue::OwnerKey,
    site: Site,
    since: Instant,
    trace: Option<[u8; 16]>,
}

struct HolderCheckout {
    owner: HolderOwner,
    slot: Arc<StdMutex<Option<HolderOwner>>>,
    queue: Arc<StdMutex<HolderQueue>>,
    priority: Arc<HolderPriority>,
    recovery: Arc<HolderRecovery>,
    generation: u64,
    disposition: PoolConnectionReturnDisposition,
    pool: PgPool,
}

impl Drop for HolderCheckout {
    fn drop(&mut self) {
        if let Ok(mut current) = self.slot.lock()
            && current.is_some_and(|owner| owner.id == self.owner.id)
        {
            *current = None;
        }
        self.priority.returned(Instant::now());
        if let Ok(mut queue) = self.queue.lock() {
            queue.returned(TokioInstant::now());
        }
        if self.disposition == PoolConnectionReturnDisposition::ReturnedToIdle {
            self.recovery.settle_writes(self.owner.id);
        }
        // SQLx drops the attachment after return to idle or local retirement.
        self.recovery
            .returned(self.generation, self.disposition, &self.pool);
        record_holder_usage(Some(self.owner.site), Some(self.owner.since.elapsed()));
    }
}

/// A source location that took or asked for the holder.
type Site = &'static std::panic::Location<'static>;

tokio::task_local! {
    /// The connection trace of the task issuing semantic passes, when a connection set one
    /// (LOGDBG-C). Diagnostics only: nothing decides on it.
    static HOLDER_TRACE: [u8;16];
    static HOLDER_GENERATIONS: std::cell::Cell<(Option<u64>,Option<u64>)>;
    static CHECKOUT_REFUSAL: std::cell::Cell<Option<HolderCheckoutRefusal>>;
    // The outer option records a refusal even if no owner was available.
    static REFUSED_CHECKOUT_OWNER: std::cell::Cell<Option<Option<Site>>>;
}

tokio::task_local! {
    static HOLDER_DEADLINE: Option<TokioInstant>;
    static PASS_ISSUANCE_DEADLINE: Option<TokioInstant>;
    static HOLDER_CONTENTION: Option<Arc<AtomicBool>>;
    static CHECKOUT_REFUSED: Option<Arc<AtomicBool>>;
    static HOLDER_USE: std::cell::Cell<HolderUse>;
}

/// What one command attempt did with the holder: how often it had it, how many commits it sent
/// and how many of those ended a read, and whether its latest request for it was refused.
#[derive(Clone, Copy, Default)]
struct HolderUse {
    acquired: u32,
    commits: u32,
    read_commits: u32,
    refused_last: bool,
    /// The owner of the latest pass, and of the first one not followed by a read commit.
    latest: Option<Site>,
    unproven: Option<Site>,
}

impl HolderUse {
    /// Every pass of the attempt ended as a completed read, so it changed nothing durable.
    /// A pass with any other end (an error, a rollback, a plain commit) is not proof.
    fn only_read(self) -> bool {
        self.acquired == self.read_commits && self.commits == self.read_commits
    }

    fn unproven(self) -> Option<Site> {
        self.unproven
            .or_else(|| self.latest.filter(|_| self.acquired > self.read_commits))
    }
}

pub(super) use holder_queue::NoHolderWait;

pub fn holder_wait_forbidden() -> bool {
    holder_queue::holder_wait_forbidden()
}

pub async fn observe_checkout_refusal<F: Future>(
    future: F,
) -> (F::Output, Option<super::HolderBusy>) {
    let refused = Arc::new(AtomicBool::new(false));
    let result = CHECKOUT_REFUSED
        .scope(Some(Arc::clone(&refused)), future)
        .await;
    (
        result,
        refused
            .load(Ordering::Relaxed)
            .then_some(super::HolderBusy(())),
    )
}

/// Follow the holder requests of one command attempt, so its caller can ask
/// [`checkout_refusal_ended_attempt`] why the attempt has no result.
pub fn track_holder_use<F: Future>(future: F) -> impl Future<Output = F::Output> {
    HOLDER_USE.scope(std::cell::Cell::default(), Box::pin(future))
}

/// The refusal that ended a tracked attempt: its latest holder request was refused. An attempt
/// that had the holder before may have issued a write, so it counts only when `read_only` or
/// when every earlier pass is proven to have ended as a read.
pub fn checkout_refusal_ended_attempt(read_only: bool) -> Option<super::HolderBusy> {
    HOLDER_USE
        .try_with(std::cell::Cell::get)
        .is_ok_and(|used| used.refused_last && (read_only || used.only_read()))
        .then_some(super::HolderBusy(()))
}

/// Whether a tracked attempt had the holder and every pass is proven to have ended as a read, so
/// an owner that failed without naming its error has issued nothing. An attempt without any pass
/// proves nothing: its owner may have failed somewhere this record does not see.
pub fn attempt_only_read() -> bool {
    HOLDER_USE
        .try_with(std::cell::Cell::get)
        .is_ok_and(|used| used.acquired > 0 && used.only_read())
}

/// Whether a tracked attempt had the holder and may have changed something durable. Such an
/// attempt is never repeated after a refusal, so its next pass is its only chance to finish.
pub(super) fn attempt_cannot_repeat() -> bool {
    HOLDER_USE
        .try_with(std::cell::Cell::get)
        .is_ok_and(|used| used.acquired > 0 && !used.only_read())
}

/// The holder passes of a tracked attempt as log fields, to explain an attempt without a result.
pub fn holder_use_fields() -> Option<String> {
    let site = |site: Option<Site>| {
        site.map_or_else(
            || "none".to_owned(),
            |at| format!("{}:{}", at.file(), at.line()),
        )
    };
    let used = HOLDER_USE.try_with(std::cell::Cell::get).ok()?;
    Some(format!(
        "passes={} commits={} read_commits={} refused_last={} latest={} unproven={}",
        used.acquired,
        used.commits,
        used.read_commits,
        used.refused_last,
        site(used.latest),
        site(used.unproven()),
    ))
}

/// Record a wait for work in front of the holder (the Channel's spell lane) that ended busy,
/// so [`checkout_refusal_ended_attempt`] reads it like a refused holder request.
pub fn note_refused_lane_wait() {
    note_holder_use(None);
}

/// A pass taken by the owner at the given place, or a refused request.
fn note_holder_use(acquired: Option<Site>) {
    update_holder_use(|used| {
        used.refused_last = acquired.is_none();
        if acquired.is_some() {
            used.unproven = used.unproven();
            used.acquired = used.acquired.saturating_add(1);
            used.latest = acquired;
        }
    });
}

/// The last pass of the attempt was rolled back as a whole, so it is no longer a possible write.
fn note_undone_pass() {
    update_holder_use(|used| used.acquired = used.acquired.saturating_sub(1));
}

/// The latest pass ended before it sent any commit: the database refused a statement (a lock or
/// statement limit) or the pass ran out of time. PostgreSQL rolls its transaction back, so the
/// pass changed nothing and the attempt ends like a refused request.
fn note_refused_statement() {
    note_undone_pass();
    update_holder_use(|used| used.refused_last = true);
}

fn holder_commits() -> u32 {
    HOLDER_USE
        .try_with(|used| used.get().commits)
        .unwrap_or_default()
}

fn update_holder_use(update: impl FnOnce(&mut HolderUse)) {
    let _ = HOLDER_USE.try_with(|used| {
        let mut next = used.get();
        update(&mut next);
        used.set(next);
    });
}

/// Record a refused holder request without a root, for owners replaced by a test double.
#[cfg(any(test, feature = "test-support"))]
pub fn note_refused_checkout_for_test() {
    note_holder_use(None);
}

/// Record a pass that ended as a read without a root, for owners replaced by a test double.
#[cfg(any(test, feature = "test-support"))]
#[track_caller]
pub fn note_read_pass_for_test() {
    note_holder_use(Some(std::panic::Location::caller()));
    update_holder_use(|used| {
        used.commits = used.commits.saturating_add(1);
        used.read_commits = used.read_commits.saturating_add(1);
    });
}

/// Counts a pass that got its connection, for tests only.
fn note_issued_pass() {
    #[cfg(any(test, feature = "test-support"))]
    let _ = PASSES.try_with(|passes| passes.fetch_add(1, Ordering::Relaxed));
}

fn note_checkout_refusal() {
    note_holder_use(None);
    let _ = CHECKOUT_REFUSED.try_with(|refused| {
        if let Some(refused) = refused {
            refused.store(true, Ordering::Relaxed);
        }
    });
}

/// Observe a checkout refusal before a returning owner can clear the evidence.
/// Callers still distinguish permanent operation errors.
pub async fn with_holder_contention<F: Future>(future: F) -> (F::Output, bool) {
    let busy = Arc::new(AtomicBool::new(false));
    let result = HOLDER_CONTENTION
        .scope(Some(Arc::clone(&busy)), future)
        .await;
    (result, busy.load(Ordering::Relaxed))
}

fn note_holder_contention(contended: bool) {
    let _ = HOLDER_CONTENTION.try_with(|busy| {
        if let Some(busy) = busy {
            busy.store(contended, Ordering::Relaxed);
        }
    });
}

/// Limit holder waits of this owner to its remaining budget.
///
/// Each wrapper here moves its operation to the heap first. An `async fn` that takes the
/// operation by value stores it again in every wrapper it passes through, so nested deadlines
/// multiplied a 0.5 MiB operation into poll frames that overflowed the 64 MiB node stack.
pub fn with_holder_deadline<F: Future>(
    deadline: TokioInstant,
    future: F,
) -> impl Future<Output = F::Output> {
    let future = Box::pin(future);
    async move {
        HOLDER_DEADLINE
            .scope(
                Some(holder_deadline().map_or(deadline, |outer| outer.min(deadline))),
                future,
            )
            .await
    }
}

/// Lifecycle compensation has its own budget after the original holder deadline.
pub fn outside_holder_deadline<F: Future>(future: F) -> impl Future<Output = F::Output> {
    HOLDER_DEADLINE.scope(None, Box::pin(future))
}

/// A fresh command window replaces an expired outer pass-issuance cutoff.
pub fn fresh_pass_issuance_deadline<F: Future>(
    deadline: TokioInstant,
    future: F,
) -> impl Future<Output = F::Output> {
    PASS_ISSUANCE_DEADLINE.scope(Some(deadline), Box::pin(future))
}

/// Bound new holder checkouts without cancelling a pass after issuance.
pub fn with_pass_issuance_deadline<F: Future>(
    deadline: TokioInstant,
    future: F,
) -> impl Future<Output = F::Output> {
    let future = Box::pin(future);
    async move {
        let deadline = pass_issuance_deadline().map_or(deadline, |outer| deadline.min(outer));
        PASS_ISSUANCE_DEADLINE.scope(Some(deadline), future).await
    }
}

/// Receipt-only work reconciles a write already issued under the live cutoff.
pub(super) async fn with_issued_receipt_deadline<F: Future>(
    deadline: TokioInstant,
    read: F,
) -> F::Output {
    HOLDER_DEADLINE
        .scope(
            Some(deadline),
            PASS_ISSUANCE_DEADLINE.scope(Some(deadline), read),
        )
        .await
}

fn pass_issuance_deadline() -> Option<TokioInstant> {
    PASS_ISSUANCE_DEADLINE
        .try_with(|deadline| *deadline)
        .ok()
        .flatten()
}

pub fn holder_deadline() -> Option<TokioInstant> {
    HOLDER_DEADLINE
        .try_with(|deadline| *deadline)
        .ok()
        .flatten()
}

/// Selects the SQL leaf deadline without allowing an expired join to shorten
/// the existing database-pass bound.
pub(crate) fn join_leaf_deadline_from(
    join: Option<TokioInstant>,
    now: TokioInstant,
) -> TokioInstant {
    join.map_or(now + DB_PASS_DEADLINE, |deadline| {
        deadline.max(now + DB_PASS_DEADLINE)
    })
}

/// Runs `future` with `trace` as the connection trace of the semantic passes it issues, and of
/// the root tasks it spawns (LOGDBG-C).
pub async fn with_holder_trace<F: Future>(trace: [u8; 16], future: F) -> F::Output {
    HOLDER_TRACE.scope(trace, future).await
}

/// Capture the owner observed at a refused checkout in this attempt, for diagnostics.
pub fn observe_refused_checkout<F: Future>(
    future: F,
) -> impl Future<Output = (F::Output, Option<Option<Site>>)> {
    let future = Box::pin(future);
    REFUSED_CHECKOUT_OWNER.scope(std::cell::Cell::new(None), async move {
        let result = future.await;
        (result, REFUSED_CHECKOUT_OWNER.with(std::cell::Cell::get))
    })
}

/// The most recent refused semantic checkout observed in one operation.
#[derive(Clone, Copy)]
pub struct HolderCheckoutRefusal {
    pub waiter: Site,
    pub owner: Option<HolderCheckoutOwner>,
}

/// Evidence sampled at refusal, before later reconciliation can return the holder.
#[derive(Clone, Copy)]
pub struct HolderCheckoutOwner {
    pub caller: Site,
    pub held: Duration,
    pub trace: Option<[u8; 16]>,
    pub connection_generation: Option<u64>,
    pub lease_generation: Option<u64>,
}

pub async fn with_holder_session<F: Future>(future: F) -> F::Output {
    HOLDER_GENERATIONS
        .scope(std::cell::Cell::new((None, None)), future)
        .await
}
pub fn set_holder_session_generations(connection: u64, lease: Option<u64>) {
    let _ = HOLDER_GENERATIONS.try_with(|g| g.set((Some(connection), lease)));
}
fn holder_generations() -> (Option<u64>, Option<u64>) {
    HOLDER_GENERATIONS
        .try_with(std::cell::Cell::get)
        .unwrap_or_default()
}
pub async fn observe_holder_checkout_refusal<F: Future>(
    future: F,
) -> (F::Output, Option<HolderCheckoutRefusal>) {
    CHECKOUT_REFUSAL
        .scope(std::cell::Cell::new(None), async {
            let result = future.await;
            (result, CHECKOUT_REFUSAL.with(std::cell::Cell::get))
        })
        .await
}
fn holder_trace() -> Option<[u8; 16]> {
    HOLDER_TRACE.try_with(|trace| *trace).ok()
}

/// The canonical UUID text: also the transport's connection trace, so holder and transport lines
/// join.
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

/// What a refused checkout met: the pass that had the holder, or why nobody could take it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blocker {
    Pass(Site),
    State(&'static str),
    /// Kept idle for an older owner: its last checkout, and whether that one was refused.
    Reserved(Option<Site>, bool),
}

impl From<&'static str> for Blocker {
    fn from(state: &'static str) -> Self {
        Self::State(state)
    }
}

impl std::fmt::Display for Blocker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pass(site) => site.fmt(formatter),
            Self::State(state) => formatter.write_str(state),
            Self::Reserved(site, refused) => write!(
                formatter,
                "reserved_for_older_owner:{}:{}",
                site_text(*site),
                if *refused {
                    "refused"
                } else {
                    "between_passes"
                }
            ),
        }
    }
}

/// Adds one to `blocker`'s count.
fn tally(counts: &mut Vec<(Blocker, u64)>, blocker: Blocker) {
    match counts.iter_mut().find(|(known, _)| *known == blocker) {
        Some((_, count)) => *count += 1,
        None => counts.push((blocker, 1)),
    }
}

/// The blocker counted most often; `none` when nothing was counted.
fn dominant(counts: &[(Blocker, u64)]) -> Blocker {
    counts
        .iter()
        .max_by_key(|(_, count)| *count)
        .map_or(Blocker::State("none"), |(blocker, _)| *blocker)
}

/// A waiter that waited at least this long for the holder is reported when it gets it.
const HOLDER_WAIT_REPORT: Duration = Duration::from_millis(500);
/// A waiter refused longer ago than this gave up; its next checkout starts a new wait.
const HOLDER_WAIT_STALE: Duration = ROOT_RECOVERY_WINDOW;

/// One call site's refused checkouts since its last successful one (LOGDBG-C). Background and
/// foreground passes of one site wait apart: a background pass never waits for its turn, so its
/// checkout neither ends nor judges the wait of a player.
struct PendingWait {
    waiter: Site,
    background: bool,
    first: Instant,
    last: Instant,
    attempts: u64,
    owners: Vec<(Blocker, u64)>,
}

static HOLDER_WAITS: StdMutex<Vec<PendingWait>> = StdMutex::new(Vec::new());

/// The wait of the background or of the foreground passes at `waiter`.
fn wait_of(waits: &[PendingWait], waiter: Site, background: bool) -> Option<usize> {
    waits
        .iter()
        .position(|wait| std::ptr::eq(wait.waiter, waiter) && wait.background == background)
}

/// Counts a refused checkout of `waiter` that met `owner`.
fn note_wait_refused(waits: &mut Vec<PendingWait>, waiter: Site, owner: Blocker, now: Instant) {
    let background = holder_queue::is_background();
    let index = wait_of(waits, waiter, background).unwrap_or_else(|| {
        waits.push(PendingWait {
            waiter,
            background,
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
    let index = wait_of(waits, waiter, holder_queue::is_background())?;
    let wait = waits.swap_remove(index);
    (now.duration_since(wait.last) <= HOLDER_WAIT_STALE
        && now.duration_since(wait.first) >= HOLDER_WAIT_REPORT)
        .then_some(wait)
}

/// Whether `wait` is worth a report. A background pass never waits: it leaves a busy holder and
/// asks again at its next tick, so one refusal followed by a checkout measures that cadence.
fn worth_reporting(wait: &PendingWait) -> bool {
    !wait.background || wait.attempts > 1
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
            oteryn_error_codes::FieldValue::Owned(dominant(&wait.owners).to_string()),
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

/// Records a refused checkout of `waiter` against the pass that holds the holder (LOGDBG-C),
/// or against `unowned`, the state of a holder that no pass had.
fn record_refused_checkout(
    slot: &StdMutex<Option<HolderOwner>>,
    waiter: Site,
    unowned: impl Into<Blocker>,
) {
    let snapshot = slot.lock().ok().and_then(|slot| *slot);
    let _ = CHECKOUT_REFUSAL.try_with(|observed| {
        observed.set(Some(HolderCheckoutRefusal {
            waiter,
            owner: snapshot.map(|o| HolderCheckoutOwner {
                caller: o.site,
                held: o.since.elapsed(),
                trace: o.trace,
                connection_generation: o.generations.0,
                lease_generation: o.generations.1,
            }),
        }))
    });
    let owner = snapshot.map(|o| o.site);
    let _ = REFUSED_CHECKOUT_OWNER.try_with(|observed| observed.set(Some(owner)));
    let blocker = owner.map_or_else(|| unowned.into(), Blocker::Pass);
    record_holder_use(Some(waiter), None, Some(blocker));
    if let Ok(mut waits) = HOLDER_WAITS.lock() {
        note_wait_refused(&mut waits, waiter, blocker, Instant::now());
    }
}

/// Reports `waiter`'s wait, if long enough, now that it has the holder (LOGDBG-C).
fn record_checkout(waiter: Site, now: Instant, trace: Option<[u8; 16]>) {
    let Some(wait) = HOLDER_WAITS
        .lock()
        .ok()
        .and_then(|mut waits| finish_wait(&mut waits, waiter, now))
        .filter(worth_reporting)
    else {
        return;
    };
    let held = now.duration_since(wait.first);
    #[cfg(test)]
    emit_holder_wait(wait, held, trace);
    #[cfg(not(test))]
    try_send_holder_wait(&HOLDER_WAIT_REPORTS, (wait, held, trace));
}

type HolderWaitReport = (PendingWait, Duration, Option<[u8; 16]>);

#[cfg(not(test))]
static HOLDER_WAIT_REPORTS: OnceLock<Option<SyncSender<HolderWaitReport>>> = OnceLock::new();

#[cfg(not(test))]
fn start_holder_diagnostics() {
    // The supervisor can write to stderr during startup. Initialize before exposing the holder.
    HOLDER_WAIT_REPORTS.get_or_init(|| {
        let (sender, receiver) = sync_channel::<HolderWaitReport>(32);
        oteryn_task_supervisor::spawn_thread_supervised("holder-diagnostics", 2 << 20, move || {
            while let Ok((wait, held, trace)) = receiver.recv() {
                emit_holder_wait(wait, held, trace);
            }
        })
        .ok()
        .map(|_| sender)
    });
}

fn try_send_holder_wait(
    reports: &OnceLock<Option<SyncSender<HolderWaitReport>>>,
    report: HolderWaitReport,
) {
    // Drop the report if the writer is unavailable or the queue is full.
    if let Some(Some(sender)) = reports.get() {
        let _ = sender.try_send(report);
    }
}

fn emit_holder_wait(wait: PendingWait, held: Duration, trace: Option<[u8; 16]>) {
    let trace = trace.map(format_trace);
    let mut line = holder_wait_line(&wait, held);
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
    /// What each refused checkout met (LOGDBG-C).
    refused_by: Vec<(Blocker, u64)>,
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

/// [`record_holder_usage`]; a refused checkout also counts `refused_by`, what it met, when
/// it was observed.
fn record_holder_use(caller: Option<Site>, held: Option<Duration>, refused_by: Option<Blocker>) {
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
    let reported = reported_callers(&mut window.callers);
    for (caller, entry) in window.callers.iter().take(reported) {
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
        if !entry.refused_by.is_empty() {
            line = line.field(
                "refused_by",
                oteryn_error_codes::FieldValue::Owned(dominant(&entry.refused_by).to_string()),
            );
        }
        oteryn_error_codes::emit(DIAGNOSTIC_PROCESS, &line);
    }
    *usage = None;
}

/// Orders the window's callers for the report and returns how many are reported: the eight
/// that held the holder longest, then up to three more that were refused most. A caller that
/// retries without waiting holds nothing, so sorting on held time alone hid the one that was
/// refused a million times in a window (staging node boot, PvP bootstrap).
fn reported_callers(callers: &mut [(Option<Site>, CallerUsage)]) -> usize {
    callers.sort_by_key(|(_, entry)| std::cmp::Reverse(entry.held));
    let held = callers.len().min(8);
    let rest = &mut callers[held..];
    rest.sort_by_key(|(_, entry)| std::cmp::Reverse(entry.refused));
    held + rest
        .iter()
        .take_while(|(_, entry)| entry.refused > 0)
        .take(3)
        .count()
}

#[cfg(test)]
#[test]
fn holder_report_names_the_most_refused_callers() {
    let usage = |held_ms, refused| CallerUsage {
        held: Duration::from_millis(held_ms),
        refused,
        ..CallerUsage::default()
    };
    let spinner = std::panic::Location::caller();
    let mut callers: Vec<(Option<Site>, CallerUsage)> =
        (1..=9).map(|held_ms| (None, usage(held_ms, 1))).collect();
    callers.push((Some(spinner), usage(0, 1_064_178)));
    callers.push((None, usage(0, 0)));
    let reported = reported_callers(&mut callers);
    assert_eq!(reported, 10);
    assert!(callers[..reported].iter().any(|(caller, entry)| {
        caller.is_some_and(|caller| std::ptr::eq(caller, spinner)) && entry.refused == 1_064_178
    }));
    assert!(
        callers[..8]
            .iter()
            .all(|(_, entry)| entry.held >= Duration::from_millis(2))
    );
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
    caller: &'static std::panic::Location<'static>,
    issued: Instant,
    measurement: Option<Hold>,
    finished: bool,
    /// The connection trace of the issuing task, when it has one (LOGDBG-C).
    trace: Option<[u8; 16]>,
}

impl PassOwner {
    fn new(caller: Site, issued: Instant) -> Self {
        Self {
            caller,
            issued,
            measurement: None,
            finished: false,
            trace: holder_trace(),
        }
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
        if let Some(hold) = &self.measurement {
            holder_metrics::released(hold, self.issued.elapsed());
        }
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
    }
}
/// The workers that the memory budget of the root pays for. [`WriteSettings::runtime_threads`]
/// tells how many the runtime has. The stacks of the further ones stand beside the budget, like
/// the connections of the read and lane pools.
const WP3_RUNTIME_WORKER_THREADS: usize = 1;
const WP3_RUNTIME_MAX_BLOCKING_THREADS: usize = 1;
/// The most worker threads that the database tasks of a process may be configured with.
pub const MAX_RUNTIME_THREADS: u32 = 64;
/// The most of them that an automatic number has.
const AUTOMATIC_RUNTIME_THREADS: usize = 4;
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
                .ok_or(DurabilityError::RootNotReady)?;
            if next > self.limit {
                return Err(DurabilityError::RootNotReady);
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
            .map_err(|_| DurabilityError::RootNotReady)?;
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
        .ok_or(DurabilityError::RootNotReady)
}

fn checked_runtime_stack_reservation(
    worker_stack_request: usize,
    blocking_pool_thread_cap: usize,
) -> Result<usize, DurabilityError> {
    worker_stack_request
        .checked_mul(blocking_pool_thread_cap)
        .ok_or(DurabilityError::RootNotReady)
}

fn conservative_heap_resident_charge(requested: usize) -> Result<usize, DurabilityError> {
    if requested == 0 {
        return Ok(0);
    }
    let word = std::mem::size_of::<usize>();
    let alignment = word.checked_mul(2).ok_or(DurabilityError::RootNotReady)?;
    let metadata = word.checked_mul(2).ok_or(DurabilityError::RootNotReady)?;
    let minimum = word.checked_mul(4).ok_or(DurabilityError::RootNotReady)?;
    let with_metadata = requested
        .checked_add(metadata)
        .ok_or(DurabilityError::RootNotReady)?;
    let rounded = with_metadata
        .checked_add(alignment - 1)
        .and_then(|value| value.checked_div(alignment))
        .and_then(|value| value.checked_mul(alignment))
        .ok_or(DurabilityError::RootNotReady)?;
    Ok(rounded.max(minimum))
}

fn arc_allocation_request<T>() -> Result<usize, DurabilityError> {
    use std::alloc::Layout;
    let counters = Layout::array::<AtomicUsize>(2).map_err(|_| DurabilityError::RootNotReady)?;
    let (layout, _) = counters
        .extend(Layout::new::<T>())
        .map_err(|_| DurabilityError::RootNotReady)?;
    Ok(layout.pad_to_align().size())
}

fn root_i_reservation_bytes(lengths: [usize; 5]) -> Result<usize, DurabilityError> {
    let mut total = std::mem::size_of::<DurabilityRootConfig>()
        .checked_add(std::mem::size_of::<DurabilityRoot>())
        .ok_or(DurabilityError::RootNotReady)?;

    for requested in lengths.into_iter().chain([
        TRANSPORT_IP_TEXT_MAX_BYTES,
        holder_queue::HOLDER_QUEUE_ALLOCATION_BYTES,
    ]) {
        total = checked_charge_add(total, conservative_heap_resident_charge(requested)?)?;
    }

    let maintenance = sqlx::pool::oteryn_wp3_root_maintenance_task_allocation_profile::<Postgres>();
    for connections in [
        ROOT_HOLDER_CONNECTIONS,
        RETAINED_RECEIPT_PUBLISHER_CONNECTIONS,
    ] {
        let pool_allocations =
            sqlx::pool::retained_pool_core_allocation_sizes::<Postgres>(connections)
                .ok_or(DurabilityError::RootNotReady)?;
        for requested in pool_allocations.into_iter().chain([
            maintenance.future_box_request,
            maintenance.task_cell_request,
        ]) {
            total = checked_charge_add(total, conservative_heap_resident_charge(requested)?)?;
        }
    }
    let recovery = HolderRecovery::allocation_profile();
    for requested in [recovery.future_box_request, recovery.task_cell_request] {
        if requested != 0 {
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
    .ok_or(DurabilityError::RootNotReady)?;
    if runtime_profile.scheduler_worker_count != WP3_RUNTIME_WORKER_THREADS
        || runtime_profile.blocking_pool_thread_cap
            != WP3_RUNTIME_WORKER_THREADS + WP3_RUNTIME_MAX_BLOCKING_THREADS
        || runtime_profile.additional_blocking_worker_limit != WP3_RUNTIME_MAX_BLOCKING_THREADS
        || runtime_profile.worker_stack_request != WP3_RUNTIME_WORKER_STACK_BYTES
    {
        return Err(DurabilityError::RootNotReady);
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
        arc_allocation_request::<HolderRecovery>()?,
        arc_allocation_request::<Notify>()?,
        arc_allocation_request::<Notify>()?,
        arc_allocation_request::<StdMutex<Option<HolderOwner>>>()?,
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
        std::str::from_utf8(&self.bytes[..self.len]).map_err(|_| DurabilityError::RootNotReady)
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
    write!(&mut text, "{transport_ip}").map_err(|_| DurabilityError::RootNotReady)?;
    retain_exact_string(text.as_str()?)
}

fn checked_retained_config_input_len(lengths: [usize; 5]) -> Result<usize, DurabilityError> {
    lengths.into_iter().try_fold(0usize, |total, length| {
        total
            .checked_add(length)
            .ok_or(DurabilityError::RootNotReady)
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
        return Err(DurabilityError::RootNotReady);
    }
    Ok(aggregate)
}

fn validate_dns_server_name(name: &str) -> Result<(), DurabilityError> {
    if !name.is_ascii() || name.ends_with('.') || name.parse::<IpAddr>().is_ok() {
        return Err(DurabilityError::RootNotReady);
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
            return Err(DurabilityError::RootNotReady);
        }
    }
    Ok(())
}

fn checked_root_der_total(current: usize, next: usize) -> Result<usize, DurabilityError> {
    let total = current
        .checked_add(next)
        .ok_or(DurabilityError::RootNotReady)?;
    if total > ROOT_CA_MAX_AGGREGATE_DER_BYTES {
        return Err(DurabilityError::RootNotReady);
    }
    Ok(total)
}

fn validate_root_ca_pem(root_ca_pem: &[u8]) -> Result<(), DurabilityError> {
    if !root_ca_pem.is_ascii() {
        return Err(DurabilityError::RootNotReady);
    }

    let has_crlf = root_ca_pem.windows(2).any(|window| window == b"\r\n");
    for (index, byte) in root_ca_pem.iter().copied().enumerate() {
        if byte == b'\r' && root_ca_pem.get(index + 1).copied() != Some(b'\n') {
            return Err(DurabilityError::RootNotReady);
        }
        if has_crlf
            && byte == b'\n'
            && index
                .checked_sub(1)
                .and_then(|i| root_ca_pem.get(i))
                .copied()
                != Some(b'\r')
        {
            return Err(DurabilityError::RootNotReady);
        }
        if !has_crlf && byte == b'\r' {
            return Err(DurabilityError::RootNotReady);
        }
    }

    let text = std::str::from_utf8(root_ca_pem).map_err(|_| DurabilityError::RootNotReady)?;
    let mut lines: Vec<&str> = if has_crlf {
        text.split("\r\n").collect()
    } else {
        text.split('\n').collect()
    };
    if lines.last() == Some(&"") {
        lines.pop();
    }
    if lines.is_empty() || lines.iter().any(|line| line.is_empty()) {
        return Err(DurabilityError::RootNotReady);
    }

    let mut index = 0usize;
    let mut certificate_count = 0usize;
    let mut aggregate_der = 0usize;
    while index < lines.len() {
        if lines[index] != "-----BEGIN CERTIFICATE-----" {
            return Err(DurabilityError::RootNotReady);
        }
        certificate_count = certificate_count
            .checked_add(1)
            .ok_or(DurabilityError::RootNotReady)?;
        if certificate_count > ROOT_CA_MAX_CERTIFICATES {
            return Err(DurabilityError::RootNotReady);
        }
        index += 1;

        let start = index;
        while index < lines.len() && lines[index] != "-----END CERTIFICATE-----" {
            index += 1;
        }
        if start == index || index >= lines.len() {
            return Err(DurabilityError::RootNotReady);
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
            return Err(DurabilityError::RootNotReady);
        }

        let encoded_len = encoded_lines.iter().try_fold(0usize, |total, line| {
            total
                .checked_add(line.len())
                .ok_or(DurabilityError::RootNotReady)
        })?;
        if encoded_len % 4 != 0 {
            return Err(DurabilityError::RootNotReady);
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
            return Err(DurabilityError::RootNotReady);
        }
        let decoded_len = encoded_len
            .checked_div(4)
            .and_then(|groups| groups.checked_mul(3))
            .and_then(|bytes| bytes.checked_sub(padding))
            .ok_or(DurabilityError::RootNotReady)?;
        if decoded_len > ROOT_CA_MAX_DER_BYTES {
            return Err(DurabilityError::RootNotReady);
        }
        let decoded = STANDARD
            .decode(encoded.as_bytes())
            .map_err(|_| DurabilityError::RootNotReady)?;
        if decoded.len() != decoded_len {
            return Err(DurabilityError::RootNotReady);
        }
        aggregate_der = checked_root_der_total(aggregate_der, decoded_len)?;
        index += 1;
    }

    if certificate_count == 0 {
        return Err(DurabilityError::RootNotReady);
    }
    Ok(())
}

fn retain_exact_string(input: &str) -> Result<String, DurabilityError> {
    let mut retained = String::with_capacity(input.len());
    if retained.capacity() != input.len() {
        return Err(DurabilityError::RootNotReady);
    }
    retained.push_str(input);
    Ok(retained)
}

fn retain_exact_bytes(input: &[u8]) -> Result<Vec<u8>, DurabilityError> {
    let mut retained = Vec::with_capacity(input.len());
    if retained.capacity() != input.len() {
        return Err(DurabilityError::RootNotReady);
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
    holder_slot: i32,
    read_connections: u32,
    writes: WriteSettings,
}

/// How the root writes. The defaults are one write connection, no member lock and a durable
/// COMMIT for every pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteSettings {
    /// Connections that write at the same time. With more than one, the holder stays beside them
    /// for the passes that have to run alone. More than the database server has cores mostly
    /// wait for each other there.
    pub connections: u32,
    /// Whether every connection holds the member lock of the slot (see `db/slot_fence.rs`).
    pub member_lock: bool,
    /// Whether a background save waits for its COMMIT to reach the disk. Without it a crash of
    /// the database server can lose the saves of the last moments, never part of one and never
    /// one before another that stayed. Actions that a player waits for always wait.
    pub background_synchronous_commit: bool,
    /// How many item actions one background save takes, and for how long.
    pub group: GroupLimits,
    /// The worker threads of the database tasks of this process; 0 takes one for each core, at
    /// most four. The first root of the process decides. They move the bytes of the connections,
    /// open and close them and run the root's own tasks, so they need not be as many as the
    /// connections. No order depends on their number: a pass waits in the holder queue or for its
    /// lane, whichever thread runs it.
    pub runtime_threads: u32,
}

impl Default for WriteSettings {
    fn default() -> Self {
        Self {
            connections: 1,
            member_lock: false,
            background_synchronous_commit: true,
            group: GroupLimits::default(),
            runtime_threads: 0,
        }
    }
}

impl WriteSettings {
    /// Several connections need the member lock: without it a new owner of the slot could start
    /// while a connection of the old one still writes.
    fn check(self) -> Result<(), DurabilityError> {
        if !(1..=MAX_WRITE_CONNECTIONS).contains(&self.connections)
            || (self.connections > 1 && !self.member_lock)
            || !self.group.valid()
            || self.runtime_threads > MAX_RUNTIME_THREADS
        {
            return Err(DurabilityError::InvalidConfiguration);
        }
        Ok(())
    }
}

impl DurabilityRootConfig {
    /// How the root writes; [`WriteSettings::default`] unless set.
    #[must_use]
    pub fn with_writes(mut self, writes: WriteSettings) -> Self {
        self.writes = writes;
        self
    }

    /// Read connections beside the write holder. Zero, the default, keeps every read on it.
    #[must_use]
    pub fn with_read_connections(mut self, connections: u32) -> Self {
        self.read_connections = connections;
        self
    }

    /// Set the stable slot within this PostgreSQL database.
    #[must_use]
    pub fn with_holder_slot(mut self, slot: i32) -> Self {
        self.holder_slot = slot;
        self
    }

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
            return Err(DurabilityError::RootNotReady);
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
            holder_slot: 0,
            read_connections: 0,
            writes: WriteSettings::default(),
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
            holder_slot: _,
            read_connections: _,
            writes: _,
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
        .statement_cache_capacity(STATEMENT_CACHE_CAPACITY)
        .options([JIT_OFF]);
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

/// How many workers `threads` means on a machine with `cores`.
fn runtime_workers(threads: u32, cores: usize) -> usize {
    match usize::try_from(threads) {
        Ok(threads @ 1..) => threads,
        _ => cores.clamp(WP3_RUNTIME_WORKER_THREADS, AUTOMATIC_RUNTIME_THREADS),
    }
}

fn build_wp3_runtime_owned(threads: u32) -> Result<tokio::runtime::Runtime, DurabilityError> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let workers = runtime_workers(threads, cores);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .max_blocking_threads(WP3_RUNTIME_MAX_BLOCKING_THREADS)
        .thread_stack_size(WP3_RUNTIME_WORKER_STACK_BYTES)
        .enable_io()
        .enable_time()
        .build()
        .map_err(|_| DurabilityError::RootNotReady)?;
    if runtime.handle().runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        return Err(DurabilityError::RootNotReady);
    }
    Ok(runtime)
}

/// The one runtime of this process. Its first root decides how many workers it has.
fn production_runtime_handle(threads: u32) -> Result<tokio::runtime::Handle, DurabilityError> {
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
        .set(build_wp3_runtime_owned(threads)?)
        .map_err(|_| DurabilityError::RootNotReady)?;
    Ok(PRODUCTION_RUNTIME
        .get()
        .ok_or(DurabilityError::RootNotReady)?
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
        .after_release(holder_recovery::idle_on_return)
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
/// Active work only takes an idle, validated holder. The root recovery task
/// owns connection establishment.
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
    fn spawn<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        match self.handle() {
            Some(handle) => handle.spawn(future),
            None => tokio::spawn(future),
        }
    }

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
    #[cfg(any(test, feature = "test-support"))]
    premium_checkout_probe: Arc<StdMutex<Option<Arc<Notify>>>>,
    recovery: Arc<HolderRecovery>,
    /// The connections of the passes that can run beside others; empty with one write connection.
    write_lanes: Arc<WriteLanes>,
    owner_places: Arc<OwnerPlaces>,
    background_synchronous_commit: bool,
    group_limits: GroupLimits,
    holder_priority: Arc<HolderPriority>,
    /// Refused owners in arrival order; an idle holder is kept for the oldest waiting one.
    holder_queue: Arc<StdMutex<HolderQueue>>,
    /// Which owner has the holder checked out, including cleanup (NBDIAG-4).
    holder_owner: Arc<StdMutex<Option<HolderOwner>>>,
    /// The deadline of the next semantic pass in milliseconds, shared by every clone:
    /// `DB_PASS_DEADLINE` except while a [`BootPassDeadline`] guard lives.
    pass_deadline_millis: Arc<AtomicU64>,
    /// Connect options for the chat relay pool (CHAT-2B): the root endpoint without the WP3
    /// budget. `None` when the root was built without them.
    relay_options: Option<Arc<PgConnectOptions>>,
    /// A separate bounded holder used by retained receipt publication and detached map reads.
    retained_receipt_publisher_pool: Arc<OnceLock<Option<PgPool>>>,
    read_pool: Arc<read_pool::ReadPool>,
    /// Recent acknowledged equipment placements, for databases without commit timestamps.
    pub(super) equipment_placements:
        Arc<StdMutex<super::character_equipment::EquipmentPlacementTimes>>,
    /// Coin reservation attempts of a scheduling write without an acknowledged COMMIT.
    pub(super) unsent_coin_attempts: super::coin_market::UnsentAttempts,
    _root_i_charge: Option<Arc<RootICharge>>,
    pub(super) staff_trust: Arc<
        std::sync::OnceLock<Option<Arc<oteryn_gameplay_durability::durability::staff::StaffTrust>>>,
    >,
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
    pub fn with_periodic_lock_budget<F: Future>(
        &self,
        future: F,
    ) -> impl Future<Output = F::Output> {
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

    /// Runs one step of a longer background operation in its own fairness grant. The grant of
    /// one operation ends a fixed time after its first pass, so on a slow store the late steps
    /// of a long operation are refused on every repetition. For a step whose completion is
    /// recorded, so that the next repetition goes on after it. A foreground caller is unchanged.
    pub fn with_own_background_operation<F: Future>(
        &self,
        future: F,
    ) -> impl Future<Output = F::Output> {
        let future = Box::pin(future);
        async move {
            if holder_queue::is_background() {
                foreground::own_operation(&self.holder_priority, future).await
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
        holder_queue::is_background().then(|| {
            self.holder_priority
                .house_cursor
                .fetch_add(1, Ordering::Relaxed)
                % count.max(1)
        })
    }

    /// Longest semantic-pass deadline a boot step may take (NODE-BOOT-DEADLINE-1).
    pub const MAX_BOOT_PASS_DEADLINE: Duration = Duration::from_secs(60);

    pub fn new(config: DurabilityRootConfig) -> Result<Self, DurabilityError> {
        let production = config.production_admission.is_some();
        let holder_slot = config.holder_slot;
        let writes = config.writes;
        writes.check()?;
        let read_pool = Arc::new(read_pool::ReadPool::new(config.read_connections));
        let expected_maintenance =
            sqlx::pool::oteryn_wp3_root_maintenance_task_allocation_profile::<Postgres>();

        let runtime = if production {
            RootRuntime::Dedicated(production_runtime_handle(writes.runtime_threads)?)
        } else {
            #[cfg(any(test, feature = "test-support"))]
            {
                RootRuntime::OwnedTestFixture {
                    runtime: Arc::new(build_wp3_runtime_owned(writes.runtime_threads)?),
                    quest_clock: quest_clock::new(),
                }
            }
            #[cfg(not(any(test, feature = "test-support")))]
            {
                return Err(DurabilityError::RootNotReady);
            }
        };
        let runtime_handle = runtime.handle().ok_or(DurabilityError::RootNotReady)?;
        let (pool, relay_options, root_i_reservation, admission, actual_maintenance) =
            build_production_root_pool(config, runtime_handle);
        if actual_maintenance != expected_maintenance {
            return Err(DurabilityError::RootNotReady);
        }

        let root_i_charge = if production {
            std::mem::forget(root_i_reservation);
            let admission = admission.ok_or(DurabilityError::RootNotReady)?;
            admission.commit();
            None
        } else {
            Some(Arc::new(RootICharge {
                _reservation: Some(root_i_reservation),
            }))
        };

        #[cfg(not(test))]
        start_holder_diagnostics();
        Ok(Self {
            pool,
            runtime,
            #[cfg(any(test, feature = "test-support"))]
            premium_checkout_probe: Arc::new(StdMutex::new(None)),
            recovery: Arc::new(HolderRecovery::new(SlotFence::new(
                holder_slot,
                writes.member_lock,
            ))),
            write_lanes: Arc::new(WriteLanes::new(writes.connections)),
            owner_places: Arc::default(),
            background_synchronous_commit: writes.background_synchronous_commit,
            group_limits: writes.group,
            holder_owner: Arc::default(),
            holder_priority: Arc::default(),
            holder_queue: Arc::default(),
            pass_deadline_millis: Arc::new(AtomicU64::new(DB_PASS_DEADLINE_MILLIS)),
            relay_options: Some(Arc::new(relay_options)),
            retained_receipt_publisher_pool: Arc::default(),
            read_pool,
            equipment_placements: Arc::default(),
            unsent_coin_attempts: Arc::default(),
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

    /// What a connection opened with [`Self::chat_relay_connect_options`] has to join before it
    /// writes. It does nothing while the root has no member lock.
    pub fn slot_member(&self) -> SlotMember {
        SlotMember::of(&self.recovery.fence)
    }

    /// The same verified endpoint and WP3 resource budget as the ordinary holder.
    fn retained_receipt_publisher_connect_options(&self) -> PgConnectOptions {
        self.pool.connect_options().as_ref().clone()
    }

    pub(super) fn retained_receipt_publisher_pool(&self) -> Result<&PgPool, DurabilityError> {
        let runtime = match self.runtime.handle() {
            Some(handle) => handle.clone(),
            None => {
                tokio::runtime::Handle::try_current().map_err(|_| DurabilityError::RootNotReady)?
            }
        };
        self.retained_receipt_publisher_pool
            .get_or_init(|| {
                let (pool, maintenance) = PgPoolOptions::new()
                    .max_connections(RETAINED_RECEIPT_PUBLISHER_CONNECTIONS)
                    .min_connections(0)
                    .acquire_timeout(DB_PASS_DEADLINE)
                    .idle_timeout(HOLDER_IDLE_TIMEOUT)
                    .max_lifetime(HOLDER_MAX_LIFETIME)
                    .after_connect(slot_fence::member(&self.recovery.fence))
                    .connect_lazy_with_oteryn_wp3_runtime(
                        self.retained_receipt_publisher_connect_options(),
                        &runtime,
                    );
                (maintenance
                    == sqlx::pool::oteryn_wp3_root_maintenance_task_allocation_profile::<Postgres>(
                    ))
                .then(|| {
                    self.recovery.fence.register(&pool);
                    pool
                })
            })
            .as_ref()
            .ok_or(DurabilityError::RootNotReady)
    }

    /// An immutable receipt existence check is routing advice. Its positive
    /// result must be re-proved by the fenced owner before publishing a reply.
    pub(super) async fn retained_receipt_exists(
        &self,
        query: &'static str,
        command: crate::foundation::CommandRef,
        deadline: TokioInstant,
    ) -> Result<bool, DurabilityError> {
        let pool = self.retained_receipt_publisher_pool()?;
        let read = |pass_deadline| async move {
            let mut connection = tokio::time::timeout_at(pass_deadline, pool.acquire())
                .await
                .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
            let result = tokio::time::timeout_at(
                pass_deadline,
                sqlx::query_scalar::<_, bool>(query)
                    .bind(command.game_session_id().as_bytes().as_slice())
                    .bind(command.command_id().get().to_string())
                    .fetch_one(&mut *connection),
            )
            .await;
            match result {
                Ok(result) => result.map_err(DurabilityError::from),
                Err(_) => {
                    connection.close_on_drop();
                    Err(DurabilityError::RootPassDeadlineExceeded)
                }
            }
        };
        let now = TokioInstant::now();
        if now >= deadline {
            return Err(DurabilityError::RootPassDeadlineExceeded);
        }
        let first = now + (deadline - now) / 2;
        match read(first).await {
            Ok(exists) => Ok(exists),
            Err(error) => {
                let retry_at = TokioInstant::now() + Duration::from_millis(50);
                if retry_at >= deadline {
                    return Err(error);
                }
                tokio::time::sleep_until(retry_at).await;
                read(deadline).await
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    #[allow(dead_code)]
    pub fn connect_test_runtime(database_url: &str) -> Result<Self, DurabilityError> {
        static NEXT_FIXTURE_ROOT: std::sync::atomic::AtomicU32 =
            std::sync::atomic::AtomicU32::new(0);
        // The holder fence is per database, and restart fixtures run a second
        // test process on the same database while the parent's roots are live:
        // key the slot by process id (below 2^22 on Linux) and root ordinal.
        let ordinal = NEXT_FIXTURE_ROOT.fetch_add(1, Ordering::Relaxed) % 512;
        let process = std::process::id() % (1 << 22);
        let slot = -1 - i32::try_from(process * 512 + ordinal).unwrap_or(i32::MAX);
        Self::connect_test_runtime_with_slot(database_url, slot)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn connect_test_runtime_with_slot(
        database_url: &str,
        holder_slot: i32,
    ) -> Result<Self, DurabilityError> {
        // Exercise the production SQL wire profile in every root-backed PG fixture.
        let options = database_url
            .parse::<PgConnectOptions>()?
            .options([JIT_OFF])
            .oteryn_wp3_resource_budget(Arc::new(RootBudgetAdapter {
                ledger: RootLedgerHandle::Test(Arc::new(RootResidentLedger::new(
                    ROOT_TOTAL_RESIDENT_BYTES,
                ))),
            }));
        #[cfg(not(test))]
        start_holder_diagnostics();
        Ok(Self {
            pool: PgPoolOptions::new()
                .max_connections(ROOT_HOLDER_CONNECTIONS)
                .min_connections(0)
                .acquire_timeout(ROOT_RECOVERY_WINDOW)
                .idle_timeout(HOLDER_IDLE_TIMEOUT)
                .max_lifetime(HOLDER_MAX_LIFETIME)
                .after_release(holder_recovery::idle_on_return)
                .connect_lazy_with(options),
            runtime: RootRuntime::AmbientTestFixture {
                quest_clock: quest_clock::new(),
            },
            #[cfg(any(test, feature = "test-support"))]
            premium_checkout_probe: Arc::new(StdMutex::new(None)),
            recovery: Arc::new(HolderRecovery::new(SlotFence::new(holder_slot, false))),
            write_lanes: Arc::new(WriteLanes::new(1)),
            owner_places: Arc::default(),
            background_synchronous_commit: true,
            group_limits: GroupLimits::default(),
            holder_owner: Arc::default(),
            holder_priority: Arc::default(),
            holder_queue: Arc::default(),
            pass_deadline_millis: Arc::new(AtomicU64::new(DB_PASS_DEADLINE_MILLIS)),
            relay_options: <PgConnectOptions as std::str::FromStr>::from_str(database_url)
                .ok()
                .map(Arc::new),
            retained_receipt_publisher_pool: Arc::default(),
            read_pool: Arc::new(read_pool::ReadPool::new(0)),
            equipment_placements: Arc::default(),
            unsent_coin_attempts: Arc::default(),
            _root_i_charge: None,
            staff_trust: Arc::default(),
        })
    }

    /// The same fixture root with read connections of its own, before it is cloned.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_test_read_connections(mut self, connections: u32) -> Self {
        self.read_pool = Arc::new(read_pool::ReadPool::new(connections));
        self
    }

    /// The same fixture root with these write settings, before it is cloned or used.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_test_writes(mut self, writes: WriteSettings) -> Result<Self, DurabilityError> {
        writes.check()?;
        let slot = self.recovery.fence.slot();
        self.recovery = Arc::new(HolderRecovery::new(SlotFence::new(
            slot,
            writes.member_lock,
        )));
        self.write_lanes = Arc::new(WriteLanes::new(writes.connections));
        self.background_synchronous_commit = writes.background_synchronous_commit;
        self.group_limits = writes.group;
        Ok(self)
    }

    /// Close the pools of a PostgreSQL test fixture before dropping its database.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn close_test_pools(&self) {
        // A clone may still own an in-flight return. Close the shared pools and
        // prevent a late reader from creating a publisher that teardown missed.
        let holder_closed = self.pool.close();
        if let Some(publisher) = self.retained_receipt_publisher_pool.get_or_init(|| None) {
            publisher.close().await;
        }
        self.read_pool.close().await;
        self.write_lanes.close().await;
        holder_closed.await;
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
        let owner = holder_queue::spawned_for(holder_queue::current_owner(), future);
        let operation = foreground::inherit_operation(owner);
        let contention = HOLDER_CONTENTION.try_with(Clone::clone).ok().flatten();
        let refused = CHECKOUT_REFUSED.try_with(Clone::clone).ok().flatten();
        self.spawn_on_runtime(CHECKOUT_REFUSED.scope(
            refused,
            HOLDER_CONTENTION.scope(
                contention,
                HOLDER_DEADLINE.scope(
                    holder_deadline(),
                    PASS_ISSUANCE_DEADLINE.scope(pass_issuance_deadline(), operation),
                ),
            ),
        ))
    }

    fn spawn_on_runtime<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        // A root task issues its passes for the task that spawned it (LOGDBG-C).
        let future = HOLDER_GENERATIONS.scope(std::cell::Cell::new(holder_generations()), future);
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
        self.runtime.spawn(future)
    }

    /// Schedule the single root worker. It keeps empty-pool demand until
    /// recovery succeeds, even if the caller stops waiting.
    pub fn request_ready(&self) {
        if self.pool.is_closed() {
            return;
        }
        if !self.is_ready() {
            self.recovery.requested.store(true, Ordering::Release);
        }
        if self.recovery.started.swap(true, Ordering::AcqRel) {
            if self.pool.size() == 0 {
                self.recovery.wake.notify_one();
            }
            return;
        }
        drop(
            self.spawn_untraced(HolderRecovery::run(Some(RecoveryWorker {
                recovery: Arc::downgrade(&self.recovery),
                pool: self.pool.clone(),
                queue: Arc::clone(&self.holder_queue),
                owner: Arc::clone(&self.holder_owner),
            }))),
        );
    }

    pub async fn await_ready(&self) -> Result<(), DurabilityError> {
        self.await_ready_by(TokioInstant::now() + ROOT_RECOVERY_WINDOW)
            .await
    }

    pub async fn await_ready_by(&self, deadline: TokioInstant) -> Result<(), DurabilityError> {
        self.await_ready_within(deadline, true).await
    }

    async fn await_ready_within(
        &self,
        deadline: TokioInstant,
        refuse_without_wait: bool,
    ) -> Result<(), DurabilityError> {
        let deadline = (TokioInstant::now() + ROOT_RECOVERY_WINDOW)
            .min(deadline)
            .min(holder_deadline().unwrap_or(deadline));
        if refuse_without_wait && holder_wait_forbidden() && !self.is_ready() {
            note_checkout_refusal();
            return Err(DurabilityError::HolderBusy(super::HolderBusy(())));
        }
        // An expired deadline refuses only a wait, so a holder that is idle now still serves.
        if TokioInstant::now() >= deadline && !self.is_ready() {
            return Err(DurabilityError::RootNotReady);
        }
        self.request_ready();
        loop {
            let returned = self.holder_return_notification();
            if self.pool.is_closed() {
                return Err(DurabilityError::RootNotReady);
            }
            if self.is_ready() {
                return Ok(());
            }
            if TokioInstant::now() >= deadline {
                return Err(DurabilityError::RootNotReady);
            }
            if let Ok(schema) = self.recovery.incompatible.lock()
                && let Some(schema) = *schema
            {
                return Err(DurabilityError::SchemaIncompatible(schema));
            }
            tokio::select! {
                () = self.pool.close_event() => return Err(DurabilityError::RootNotReady),
                result = tokio::time::timeout_at(deadline, returned) => {
                    if result.is_err() {
                        self.report_stuck_holder();
                        return Err(DurabilityError::RootNotReady);
                    }
                }
            }
        }
    }

    /// Checkout only an already-idle holder. This method never establishes a connection.
    /// While an owner refused earlier still waits, a later owner is refused too, so the idle
    /// holder goes to the oldest waiting owner (see [`HolderWaiter`]).
    /// A scheduled owner instead observes the bounded background preference policy.
    #[track_caller]
    pub fn checkout_ready(&self) -> super::CheckoutResult<PoolConnection<Postgres>> {
        self.checkout_ready_at(std::panic::Location::caller())
    }

    #[track_caller]
    #[cfg(test)]
    pub(crate) fn try_acquire_ready(&self) -> Result<PoolConnection<Postgres>, DurabilityError> {
        Self::legacy_checkout(self.checkout_ready())
    }

    /// Preserve the readiness error expected by the legacy `try_*` entry points.
    fn legacy_checkout<T>(checkout: super::CheckoutResult<T>) -> Result<T, DurabilityError> {
        match checkout.checkout_outcome() {
            super::CheckoutOutcome::Acquired(value) => Ok(value),
            super::CheckoutOutcome::Busy(_) => Err(DurabilityError::RootNotReady),
            super::CheckoutOutcome::Failed(error) => Err(error),
        }
    }

    fn checkout_ready_at(&self, site: Site) -> super::CheckoutResult<PoolConnection<Postgres>> {
        self.checkout_ready_measured(site, &mut Refusal::Deadline)
    }

    fn checkout_ready_measured(
        &self,
        site: Site,
        refusal: &mut Refusal,
    ) -> super::CheckoutResult<PoolConnection<Postgres>> {
        use super::{CheckoutOutcome, CheckoutResult, HolderBusy};
        if pass_issuance_deadline().is_some_and(|deadline| TokioInstant::now() >= deadline) {
            note_holder_use(None);
            return CheckoutResult::from_outcome(CheckoutOutcome::Busy(HolderBusy::deadline()));
        }
        if holder_queue::is_background() {
            return self.checkout_background_measured(site, refusal);
        }
        *refusal = Refusal::QueueLock;
        let owner = holder_queue::current_owner();
        let now = Instant::now();
        let Ok(mut queue) = self.holder_queue.lock() else {
            return CheckoutResult::from_outcome(CheckoutOutcome::Failed(
                DurabilityError::RootTaskFailed,
            ));
        };
        note_holder_contention(false);
        let reserved = queue.turn(owner, TokioInstant::now()) == Turn::Kept;
        *refusal = if reserved {
            Refusal::OlderTicket
        } else {
            Refusal::ForegroundPriority
        };
        if !reserved
            && let Some((holder, tracked)) = self.holder_priority.foreground_checkout(now, || {
                let holder = self.checkout_idle_holder(site);
                if holder.is_none() {
                    *refusal = self.pool_refusal();
                }
                holder
            })
        {
            queue.taken();
            queue.served(owner);
            queue.seen_at(owner, site);
            drop(queue);
            record_checkout(site, tracked.since, tracked.trace);
            return CheckoutResult::from_outcome(CheckoutOutcome::Acquired(holder));
        }
        self.write_lanes.alone_refused();
        let kept = self.pool.num_idle() > 0;
        if !self.pool.is_closed() && (reserved || !self.holder_priority.foreground_can_attempt(now))
        {
            note_holder_contention(true);
        }
        let (looked, older) = (TokioInstant::now(), queue.older_owner(owner));
        queue.refused(owner, looked);
        queue.seen_at(owner, site);
        drop(queue);
        // A holder kept idle for an older owner needs no recovery.
        if !kept {
            self.request_ready();
        }
        let unowned = if reserved {
            older.map_or(Blocker::Reserved(None, false), |(site, refused)| {
                Blocker::Reserved(site, refused)
            })
        } else if !self.holder_priority.foreground_can_attempt(now) {
            Blocker::State("reserved_for_background")
        } else {
            Blocker::State(self.unowned_state())
        };
        record_refused_checkout(&self.holder_owner, site, unowned);
        CheckoutResult::from_outcome(if self.pool.is_closed() {
            CheckoutOutcome::Failed(DurabilityError::RootTaskFailed)
        } else {
            note_checkout_refusal();
            CheckoutOutcome::Busy(HolderBusy(()))
        })
    }

    /// What the root did last to get its holder: the reason when it does not start.
    pub fn holder_step(&self) -> &'static str {
        self.recovery.step()
    }

    /// How much one background save takes.
    pub const fn group_limits(&self) -> GroupLimits {
        self.group_limits
    }

    /// Why a holder that no pass has can still not be taken.
    fn unowned_state(&self) -> &'static str {
        if self.write_lanes.has_holder() {
            "shared_group"
        } else if self.recovery.validated.load(Ordering::Acquire) == 0 || self.pool.size() == 0 {
            self.recovery.step()
        } else {
            "returning"
        }
    }

    fn checkout_idle_holder(&self, site: Site) -> Option<(PoolConnection<Postgres>, HolderOwner)> {
        let mut current = self.holder_owner.lock().ok()?;
        let generation = self.recovery.validated.load(Ordering::Acquire);
        let connection = (generation != 0).then(|| self.pool.try_acquire()).flatten();
        note_holder_contention(connection.is_none() && current.is_some() && !self.pool.is_closed());
        let mut connection = connection?;
        note_issued_pass();
        note_holder_use(Some(site));
        static NEXT_CHECKOUT: AtomicU64 = AtomicU64::new(0);
        let owner = HolderOwner {
            generations: holder_generations(),
            id: NEXT_CHECKOUT.fetch_add(1, Ordering::Relaxed),
            key: holder_queue::current_owner(),
            site,
            since: Instant::now(),
            trace: holder_trace(),
        };
        *current = Some(owner);
        self.recovery.checked_out(owner.id);
        let mut checkout = HolderCheckout {
            owner,
            slot: Arc::clone(&self.holder_owner),
            queue: Arc::clone(&self.holder_queue),
            priority: Arc::clone(&self.holder_priority),
            recovery: Arc::clone(&self.recovery),
            generation,
            disposition: PoolConnectionReturnDisposition::NoEvidence,
            pool: self.pool.clone(),
        };
        connection.oteryn_track_checkout(move |disposition| {
            checkout.disposition = disposition;
            drop(checkout);
        });
        Some((connection, owner))
    }

    /// Current checkout or idle reservation proves contention at an unissued checkout.
    pub fn holder_contended(&self) -> bool {
        !self.pool.is_closed()
            && if self.is_ready() {
                if holder_queue::is_background() {
                    !self.holder_priority.background_can_attempt(Instant::now())
                } else {
                    self.holder_turn() == Turn::Kept
                        || !self.holder_priority.foreground_can_attempt(Instant::now())
                }
            } else {
                self.holder_owner.lock().is_ok_and(|owner| owner.is_some())
            }
    }

    pub fn holder_owner_description(&self) -> Option<String> {
        let current = self.holder_owner.lock().ok()?.as_ref().copied();
        if let Some(owner) = current {
            return Some(format!(
                "{:?} caller={} held_ms={}",
                owner.key,
                owner.site,
                owner.since.elapsed().as_millis()
            ));
        }
        if !self.is_ready() || self.pool.is_closed() {
            return None;
        }
        let now = Instant::now();
        let queue_now = TokioInstant::now();
        if let Some((owner, since)) = self
            .holder_queue
            .lock()
            .ok()?
            .reservation(holder_queue::current_owner(), queue_now)
        {
            return Some(format!(
                "{owner:?} waiting_ms={}",
                queue_now.duration_since(since).as_millis()
            ));
        }
        (!self.holder_priority.foreground_can_attempt(now))
            .then(|| "scheduled background turn".into())
    }

    /// Takes the current owner's place in the holder queue after a refused checkout that it
    /// retries. `None` when the queue is full, or an outer retry of the same owner already
    /// holds the place.
    pub fn holder_waiter(&self) -> Option<HolderWaiter> {
        self.holder_waiter_by(TokioInstant::now() + ROOT_RECOVERY_WINDOW)
    }

    /// Observe the next refused Premium checkout from a test producer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn probe_premium_checkout_for_test(&self) -> Arc<Notify> {
        let probe = Arc::new(Notify::new());
        if let Ok(mut slot) = self.premium_checkout_probe.lock() {
            *slot = Some(Arc::clone(&probe));
        }
        probe
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn notify_premium_checkout_wait(&self) {
        if let Ok(mut slot) = self.premium_checkout_probe.lock()
            && let Some(probe) = slot.take()
        {
            probe.notify_one();
        }
    }

    pub(super) fn premium_checkout_attempt(&self, attempt: u32, waited: Duration, ready: bool) {
        use oteryn_error_codes::{FieldValue, Level, Line};
        let line = Line::new(Level::Debug, "durability", "premium_checkout_attempt")
            .field("attempt", FieldValue::U64(u64::from(attempt)))
            .field(
                "checkout_owner",
                FieldValue::Owned(
                    self.holder_owner_description()
                        .unwrap_or_else(|| "none".to_owned()),
                ),
            )
            .field("waited_ms", millis(waited))
            .field(
                "ready",
                FieldValue::Token(if ready { "true" } else { "false" }),
            );
        oteryn_error_codes::emit(DIAGNOSTIC_PROCESS, &line);
    }

    /// Reserve the holder only through this operation's remaining budget.
    pub fn holder_waiter_by(&self, deadline: TokioInstant) -> Option<HolderWaiter> {
        if holder_wait_forbidden() || holder_queue::is_background() {
            return None;
        }
        let deadline = holder_deadline().map_or(deadline, |outer| outer.min(deadline));
        HolderWaiter::enqueue(&self.holder_queue, &self.recovery.readiness, deadline)
    }

    /// A FIFO head must not reserve the holder against an owner it waits for.
    pub async fn without_holder_reservation<F: Future>(&self, future: F) -> F::Output {
        holder_queue::without_reservation(&self.holder_queue, future).await
    }

    /// A nested retry can use its outer owner's ticket. At queue capacity a
    /// new foreground waiter refuses promptly instead of polling without one.
    pub fn has_holder_waiter(&self) -> bool {
        self.holder_queue
            .lock()
            .is_ok_and(|queue| queue.notification(holder_queue::current_owner()).is_some())
    }

    /// Waits for the retry of a step that found the holder busy, for an owner holding a
    /// [`HolderWaiter`]. When the holder is idle and this owner is the oldest refused owner
    /// still waiting, the retry starts at once; later owners are refused for a short while, so it
    /// takes the holder ahead of them on its way back to the checkout. A holder checked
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
        if holder_wait_forbidden() {
            note_checkout_refusal();
            return false;
        }
        self.wait_turn_of(holder_queue::current_owner(), earliest, latest)
            .await
    }

    pub async fn wait_parked_turn(
        &self,
        waiter: &HolderWaiter,
        earliest: tokio::time::Instant,
        latest: tokio::time::Instant,
    ) -> bool {
        if holder_wait_forbidden() {
            return false;
        }
        self.wait_turn_of(waiter.owner(), earliest, latest).await
    }

    async fn wait_turn_of(
        &self,
        owner: holder_queue::OwnerKey,
        earliest: tokio::time::Instant,
        latest: tokio::time::Instant,
    ) -> bool {
        let ready = self
            .holder_queue
            .lock()
            .ok()
            .and_then(|queue| queue.notification(owner))
            .unwrap_or_else(|| Arc::clone(&self.recovery.readiness));
        let mut waited = false;
        loop {
            let mut returned = std::pin::pin!(ready.notified());
            returned.as_mut().enable();
            if self.pool.size() == 0 {
                return false;
            }
            if let Ok(mut queue) = self.holder_queue.lock() {
                queue.attending(owner);
            }
            if self.is_ready() && self.holder_priority.foreground_can_attempt(Instant::now()) {
                match self.holder_queue.lock().map_or(Turn::Kept, |queue| {
                    queue.turn(owner, tokio::time::Instant::now())
                }) {
                    Turn::Mine => return true,
                    Turn::Free => {
                        let retry_at = if waited { earliest.min(latest) } else { latest };
                        tokio::time::sleep_until(retry_at).await;
                        return true;
                    }
                    Turn::Kept => {}
                }
            }
            // Stale tickets age out without sending a notification.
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
            .map_or(Turn::Kept, |queue| queue.turn(owner, TokioInstant::now()))
    }

    /// Ask the worker to establish readiness within the caller's budget.
    /// Establish this root's own holder within the recovery window. This is root
    /// maintenance, not a wait for another owner's busy holder, so a caller under
    /// a no-holder-wait permit can still bring up a fresh root (as on `main`).
    pub async fn maintain_ready_once(&self) -> Result<bool, DurabilityError> {
        self.await_ready_within(TokioInstant::now() + ROOT_RECOVERY_WINDOW, false)
            .await
            .map(|()| true)
    }

    /// Names the pass that kept the holder through a whole recovery window (NBDIAG-4).
    fn report_stuck_holder(&self) {
        let Some(owner) = self.holder_owner.lock().ok().and_then(|owner| *owner) else {
            // The pool finished cleanup between the deadline and this observation.
            return;
        };
        eprintln!(
            "DURABILITY_HOLDER_STUCK owner={:?} caller={} held_ms={}",
            owner.key,
            owner.site,
            owner.since.elapsed().as_millis(),
        );
        let trace = owner.trace.map(format_trace);
        let mut line = holder_stuck_line(Some((owner.site, owner.since.elapsed())));
        if let Some(trace) = trace.as_deref() {
            line = line.trace(trace);
        }
        oteryn_error_codes::emit(DIAGNOSTIC_PROCESS, &line);
    }

    #[must_use]
    pub fn is_ready(&self) -> bool {
        let generation = self.recovery.validated.load(Ordering::Acquire);
        generation != 0
            && self.pool.num_idle() > 0
            && self.recovery.validated.load(Ordering::Acquire) == generation
    }

    /// A readiness hint for a background retry outside its previous operation grant.
    /// The checkout still arbitrates priority and readiness together.
    pub fn background_holder_ready(&self) -> bool {
        self.is_ready() && self.holder_priority.background_can_attempt(Instant::now())
    }

    /// Give an active scheduled checkpoint one bounded return after the
    /// foreground preference window expires. A failed turn remains retryable
    /// by the scheduler and cannot reserve an idle holder indefinitely.
    pub async fn await_scheduled_holder_turn(&self) -> bool {
        if !holder_queue::is_background() {
            return true;
        }
        if holder_wait_forbidden() {
            note_checkout_refusal();
            return false;
        }
        let returned = self.holder_return_notification();
        let now = Instant::now();
        let deadline = now + foreground::BACKGROUND_HANDOFF;
        if !self.holder_priority.reserve_background_turn(now, deadline) {
            return false;
        }
        if self.is_ready() {
            return true;
        }
        tokio::time::timeout_at(TokioInstant::from_std(deadline), returned)
            .await
            .is_ok()
            && self.is_ready()
    }

    /// Subscribe before checking readiness. Returns published with `notify_waiters`
    /// are observable from creation of the future, before its first poll.
    pub fn holder_return_notification(&self) -> impl Future<Output = ()> + '_ {
        self.recovery.readiness.notified()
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
        if holder_wait_forbidden() {
            note_checkout_refusal();
            return;
        }
        let mut returned = std::pin::pin!(self.recovery.readiness.notified());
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
        !self.pool.is_closed()
            && !self.is_ready()
            && (self.recovery.validated.load(Ordering::Acquire) == 0
                || self.pool.size() == 0
                || self.recovery.requested.load(Ordering::Acquire))
    }

    /// Stable identity of this root shared by all of its clones.
    pub fn root_identity(&self) -> usize {
        Arc::as_ptr(&self.recovery) as usize
    }

    /// Liveness of this root's identity; it expires only when every clone of
    /// the root is gone, so a reused identity is never mistaken for this root.
    pub fn root_liveness(&self) -> std::sync::Weak<dyn std::any::Any + Send + Sync> {
        let liveness: Arc<dyn std::any::Any + Send + Sync> = self.recovery.clone();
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

    pub(super) fn pass_deadline(&self) -> Duration {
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
            .ok_or(DurabilityError::RootNotReady)
    }

    /// A scheduled pass yields to waiting foreground work without creating a
    /// connection or a maintenance demand. A real ready miss keeps its old demand.
    #[track_caller]
    pub(crate) fn try_issue_background_semantic_pass(
        &self,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        Self::legacy_checkout(self.checkout_background_semantic_pass())
    }

    /// [`Self::try_issue_background_semantic_pass`] for a job that must not starve: once its
    /// attempts have been refused for too long, one attempt waits for the holder's next return
    /// ahead of foreground owners.
    #[track_caller]
    pub(crate) fn issue_overdue_background_semantic_pass(
        &self,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> + Send + '_ {
        self.issue_waiting_background_pass_at(std::panic::Location::caller(), false)
    }

    /// One pass of a World step that is due now and made of several passes, such as a raid wave.
    /// Refused at any of them, the whole step starts again, so on a busy World it never ended:
    /// a refused pass waits for the holder's next return. A foreground caller has one attempt.
    #[track_caller]
    pub(crate) fn issue_due_step_pass(
        &self,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> + Send + '_ {
        let caller = std::panic::Location::caller();
        async move {
            if holder_queue::is_background() {
                self.issue_waiting_background_pass_at(caller, true).await
            } else {
                self.try_issue_semantic_pass_at(caller)
            }
        }
    }

    /// `due`: the first refused attempt waits already.
    fn issue_waiting_background_pass_at(
        &self,
        caller: Site,
        due: bool,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> + Send + '_ {
        async move {
            let first =
                Self::legacy_checkout(self.checkout_background_semantic_pass_at(caller, None));
            let now = Instant::now();
            if !matches!(first, Err(DurabilityError::RootNotReady))
                || holder_wait_forbidden()
                || !(due || self.holder_priority.refused_too_long(caller, now))
            {
                if first.is_ok() {
                    self.holder_priority.had_turn(caller);
                }
                return first;
            }
            let end = now + foreground::OVERDUE_WAIT;
            loop {
                let mut returned = std::pin::pin!(self.recovery.readiness.notified());
                returned.as_mut().enable();
                self.holder_priority
                    .claim_background_turn(Instant::now(), end);
                let pass =
                    Self::legacy_checkout(self.checkout_background_semantic_pass_at(caller, None));
                if !matches!(pass, Err(DurabilityError::RootNotReady)) {
                    self.holder_priority.had_turn(caller);
                    return pass;
                }
                if tokio::time::timeout_at(TokioInstant::from_std(end), returned)
                    .await
                    .is_err()
                {
                    return pass;
                }
            }
        }
    }

    #[track_caller]
    pub fn checkout_background_semantic_pass(&self) -> super::CheckoutResult<IssuedSemanticPass> {
        let caller = std::panic::Location::caller();
        self.checkout_background_semantic_pass_at(caller, None)
    }

    /// Apply an earlier deadline while retaining background holder arbitration.
    #[track_caller]
    pub fn checkout_background_semantic_pass_by(
        &self,
        deadline: TokioInstant,
    ) -> super::CheckoutResult<IssuedSemanticPass> {
        let caller = std::panic::Location::caller();
        self.checkout_background_semantic_pass_at(caller, Some(deadline))
    }

    fn checkout_background_semantic_pass_at(
        &self,
        caller: Site,
        budget: Option<TokioInstant>,
    ) -> super::CheckoutResult<IssuedSemanticPass> {
        use super::{CheckoutOutcome, CheckoutResult};
        let now = TokioInstant::now();
        let deadline = match budget {
            Some(budget) if budget <= now => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Failed(
                    DurabilityError::RootPassDeadlineExceeded,
                ));
            }
            Some(budget) => bounded_pass_deadline(now, self.pass_deadline(), budget),
            None => match self.semantic_deadline() {
                Ok(deadline) => deadline,
                Err(error) => return CheckoutResult::from_outcome(CheckoutOutcome::Failed(error)),
            },
        };
        let holder = match self.checkout_background_ready(caller).checkout_outcome() {
            CheckoutOutcome::Acquired(holder) => holder,
            CheckoutOutcome::Busy(busy) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Busy(busy));
            }
            CheckoutOutcome::Failed(error) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Failed(error));
            }
        };
        let issued = Instant::now();
        CheckoutResult::from_outcome(CheckoutOutcome::Acquired(IssuedSemanticPass {
            runtime: self.runtime.clone(),
            recovery: Arc::clone(&self.recovery),
            holder,
            deadline,
            budget: PassBudget {
                pass: self.pass_deadline(),
                end: None,
            },
            owner: PassOwner::new(caller, issued),
            keys: None,
            lane: None,
        }))
    }

    fn checkout_background_ready(
        &self,
        caller: Site,
    ) -> super::CheckoutResult<PoolConnection<Postgres>> {
        self.checkout_background_measured(caller, &mut Refusal::Deadline)
    }
    fn pool_refusal(&self) -> Refusal {
        if self.pool.size() == 0 || self.pool.is_closed() {
            Refusal::NoLiveHolder
        } else {
            Refusal::HolderBusy
        }
    }
    fn checkout_background_measured(
        &self,
        caller: Site,
        refusal: &mut Refusal,
    ) -> super::CheckoutResult<PoolConnection<Postgres>> {
        use super::{CheckoutOutcome, CheckoutResult, HolderBusy};
        *refusal = Refusal::ForegroundPriority;
        note_holder_contention(false);
        let outcome = self
            .holder_priority
            .background(Instant::now(), ROOT_RECOVERY_WINDOW, || {
                // Priority already granted this operation its fairness turn. The ticket
                // queue must not reserve an idle holder against that grant.
                let holder = self.checkout_idle_holder(caller);
                if holder.is_none() {
                    *refusal = self.pool_refusal();
                    self.request_ready();
                }
                holder
            })
            .map(|(holder, owner)| {
                if let Ok(mut queue) = self.holder_queue.lock() {
                    queue.taken();
                }
                record_checkout(caller, owner.since, owner.trace);
                CheckoutOutcome::Acquired(holder)
            })
            .unwrap_or_else(|| {
                if !self.pool.is_closed()
                    && !self.holder_priority.background_can_attempt(Instant::now())
                {
                    note_holder_contention(true);
                }
                self.write_lanes.alone_refused();
                let foreground = !self.holder_priority.background_can_attempt(Instant::now());
                let unowned = if foreground {
                    "reserved_for_foreground"
                } else {
                    self.unowned_state()
                };
                record_refused_checkout(&self.holder_owner, caller, unowned);
                if self.pool.is_closed() {
                    CheckoutOutcome::Failed(DurabilityError::RootTaskFailed)
                } else {
                    note_checkout_refusal();
                    CheckoutOutcome::Busy(HolderBusy(()))
                }
            });
        CheckoutResult::from_outcome(outcome)
    }

    #[track_caller]
    pub(crate) fn try_issue_semantic_pass(&self) -> Result<IssuedSemanticPass, DurabilityError> {
        self.try_issue_semantic_pass_at(std::panic::Location::caller())
    }

    fn try_issue_semantic_pass_at(
        &self,
        caller: Site,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        Self::legacy_checkout(self.checkout_semantic_pass_at(caller))
    }

    #[track_caller]
    pub fn checkout_semantic_pass(&self) -> super::CheckoutResult<IssuedSemanticPass> {
        self.checkout_semantic_pass_at(std::panic::Location::caller())
    }

    pub(super) fn issue_tagged_semantic_pass(
        &self,
        tag: Tag,
        caller: Site,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        let start = Instant::now();
        let mut reason = Refusal::Deadline;
        match Self::legacy_checkout(self.checkout_semantic_measured(caller, &mut reason)) {
            Ok(mut pass) => {
                pass.owner.measurement =
                    Some(Hold::new(tag, pass.owner.issued.duration_since(start)));
                Ok(pass)
            }
            Err(error) => {
                holder_metrics::refused(tag, start.elapsed(), reason);
                Err(error)
            }
        }
    }
    fn checkout_semantic_pass_at(&self, caller: Site) -> super::CheckoutResult<IssuedSemanticPass> {
        self.checkout_semantic_measured(caller, &mut Refusal::Deadline)
    }
    fn checkout_semantic_measured(
        &self,
        caller: Site,
        reason: &mut Refusal,
    ) -> super::CheckoutResult<IssuedSemanticPass> {
        use super::{CheckoutOutcome, CheckoutResult};
        let deadline = match self.semantic_deadline() {
            Ok(deadline) => deadline,
            Err(error) => return CheckoutResult::from_outcome(CheckoutOutcome::Failed(error)),
        };
        let holder = match self
            .checkout_ready_measured(caller, reason)
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(holder) => holder,
            CheckoutOutcome::Busy(busy) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Busy(busy));
            }
            CheckoutOutcome::Failed(error) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Failed(error));
            }
        };
        let issued = Instant::now();
        CheckoutResult::from_outcome(CheckoutOutcome::Acquired(IssuedSemanticPass {
            runtime: self.runtime.clone(),
            recovery: Arc::clone(&self.recovery),
            holder,
            deadline,
            budget: PassBudget {
                pass: self.pass_deadline(),
                end: None,
            },
            owner: PassOwner::new(caller, issued),
            keys: None,
            lane: None,
        }))
    }

    /// [`Self::try_issue_semantic_pass`] for work owed to an explicit operation
    /// budget. The holder deadline gates issuance but does not shorten a pass
    /// after it starts.
    #[track_caller]
    pub(crate) fn try_issue_semantic_pass_by(
        &self,
        deadline: TokioInstant,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        self.try_issue_semantic_pass_by_at(deadline, std::panic::Location::caller())
    }

    fn try_issue_semantic_pass_by_at(
        &self,
        deadline: TokioInstant,
        caller: Site,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        let issued = Instant::now();
        let now = TokioInstant::now();
        // The join deadline bounds holder waits only; a pass that finds an idle
        // holder starts under its own explicit budget.
        if deadline <= now {
            return Err(DurabilityError::RootPassDeadlineExceeded);
        }
        let holder = Self::legacy_checkout(self.checkout_ready_at(caller))?;
        Ok(IssuedSemanticPass {
            runtime: self.runtime.clone(),
            recovery: Arc::clone(&self.recovery),
            holder,
            deadline: bounded_pass_deadline(now, self.pass_deadline(), deadline),
            budget: PassBudget {
                pass: self.pass_deadline(),
                end: Some(deadline),
            },
            owner: PassOwner::new(caller, issued),
            keys: None,
            lane: None,
        })
    }
    fn semantic_deadline(&self) -> Result<TokioInstant, DurabilityError> {
        Ok(TokioInstant::now() + self.pass_deadline())
    }
}

/// The earlier of the ordinary pass deadline from `now` and an explicit pass budget.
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
    runtime: RootRuntime,
    recovery: Arc<HolderRecovery>,
    holder: PoolConnection<Postgres>,
    deadline: TokioInstant,
    /// What a pass on this holder may take, so a second pass gets its own deadline.
    budget: PassBudget,
    /// When the holder was checked out, and by which call site (NBDIAG-3, NBDIAG-4).
    owner: PassOwner,
    /// The owners of a shared pass; `None` for one that is alone in the whole database.
    keys: Option<pass_locks::PassKeys>,
    /// What a pass on a write lane has beside it; `None` on the holder.
    lane: Option<Arc<LanePass>>,
}

#[derive(Clone, Copy)]
struct PassBudget {
    pass: Duration,
    /// The explicit operation budget of [`DurabilityRoot::try_issue_semantic_pass_by`].
    end: Option<TokioInstant>,
}

impl PassBudget {
    fn deadline(self) -> TokioInstant {
        let now = TokioInstant::now();
        self.end.map_or(now + self.pass, |end| {
            bounded_pass_deadline(now, self.pass, end)
        })
    }
}

/// The second and last pass on a holder kept by [`IssuedSemanticPass::run_then_keep`].
/// It runs one operation or releases the holder; it cannot keep the holder again.
#[must_use = "run the second operation or release the holder"]
pub(super) struct FinalSemanticPass(IssuedSemanticPass);

impl FinalSemanticPass {
    pub(super) async fn run<T, F>(self, operation: F) -> Result<T, DurabilityError>
    where
        T: Send,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>>
            + Send,
    {
        self.0.run(operation).await
    }

    pub(super) async fn run_with_context<T, C, F>(
        self,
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
        self.0.run_with_context(context, operation).await
    }

    /// Return the holder when the first operation already answered the command.
    pub(super) async fn release(mut self) -> Result<(), DurabilityError> {
        self.0.owner.finished = true;
        self.0.return_result(Ok(())).await
    }
}

/// A completed operation whose holder still needs an observed pool return.
#[must_use = "finish the observed holder return after releasing volatile guards"]
pub struct SemanticPassReturn<T> {
    pass: IssuedSemanticPass,
    result: Result<T, DurabilityError>,
}

impl<T> SemanticPassReturn<T> {
    pub fn result(&self) -> &Result<T, DurabilityError> {
        &self.result
    }

    pub async fn finish(self) -> Result<T, DurabilityError> {
        self.pass.return_result(self.result).await
    }

    pub(super) async fn finish_receipted_write(self) -> Result<T, DurabilityError> {
        let cleanup_result = match &self.result {
            Err(DurabilityError::CommitOutcomeUnknown) => {
                Err(DurabilityError::CommitOutcomeUnknown)
            }
            Err(DurabilityError::RootPassDeadlineExceeded) => {
                Err(DurabilityError::RootPassDeadlineExceeded)
            }
            _ => Ok(()),
        };
        let _ = self.pass.return_result(cleanup_result).await;
        self.result
    }
}

impl IssuedSemanticPass {
    /// The pass of these owners. It has the one holder, so it is alone in this process, and in the
    /// database it keeps out only the passes of the same owners.
    pub(super) fn of_owners(mut self, keys: pass_locks::PassKeys) -> Self {
        self.keys = Some(keys);
        self
    }

    /// Decision A: a join deadline may extend this pass's existing deadline,
    /// never shorten it; the outer timer and the SQL timeouts both use it.
    pub(crate) fn extended_to_join(mut self, join: Option<TokioInstant>) -> Self {
        if let Some(join) = join {
            self.deadline = self.deadline.max(join);
        }
        self
    }

    /// Give one atomic Market expiry time for the deferred custody checks at
    /// the supported escrow item limit.
    pub(super) fn with_market_expiry_budget(mut self, end: TokioInstant) -> Self {
        let expiry_deadline = end.min(TokioInstant::now() + Duration::from_secs(5));
        self.deadline = expiry_deadline;
        self
    }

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

    /// Run a pass that only reads as its own task.
    ///
    /// A pass driven inside its caller's task sends each statement only when that task is polled
    /// again. The Channel's task also computes creature turns, so the one holder stood idle
    /// between two statements. As its own task the read keeps the holder for its statements only.
    /// It goes on when the caller is cancelled and then keeps the holder until it ends, at most
    /// until its pass deadline. A write, whose outcome the caller has to learn, must not use it.
    pub(super) async fn run_read_as_task<T, F>(self, operation: F) -> Result<T, DurabilityError>
    where
        T: Send + 'static,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>>
            + Send
            + 'static,
    {
        let runtime = self.runtime.clone();
        let periodic = PERIODIC_LOCK_BUDGET.try_with(|()| ()).is_ok();
        let read = HOLDER_USE.scope(std::cell::Cell::default(), async move {
            let read = self.run(operation);
            let result = if periodic {
                PERIODIC_LOCK_BUDGET.scope((), read).await
            } else {
                read.await
            };
            Ok((result, HOLDER_USE.with(std::cell::Cell::get)))
        });
        #[cfg(any(test, feature = "test-support"))]
        let (read, stall) = carry_commit_faults(read);
        let read = match holder_trace() {
            Some(trace) => runtime.spawn(HOLDER_TRACE.scope(trace, read)),
            None => runtime.spawn(read),
        };
        let (result, used) = await_root_task(read).await?;
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(Some(stall)) = stall.lock().map(|mut stall| stall.take()) {
            let _ = STALL_COMMIT_RESPONSE.try_with(|caller| caller.set(stall));
        }
        // The caller counted the checkout; its attempt also needs how the pass ended.
        update_holder_use(|attempt| {
            attempt.commits = attempt.commits.saturating_add(used.commits);
            attempt.read_commits = attempt.read_commits.saturating_add(used.read_commits);
        });
        result
    }

    /// Keep borrowed real owner context scoped to this existing bounded pass.
    /// The context is an input borrow, not a captured 'static controller or a
    /// copied authority. Holder acquisition, deadline, unknown-COMMIT handling
    /// and observed pool return are exactly the ordinary semantic-pass path.
    pub async fn run_with_context<T, C, F>(
        self,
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
        self.run_before_pool_return(context, operation)
            .await
            .finish()
            .await
    }

    /// This pass as the last one on its holder, for an owner that takes either.
    pub(super) fn last(self) -> FinalSemanticPass {
        FinalSemanticPass(self)
    }

    /// Commit a first operation and keep the holder for exactly one more pass.
    ///
    /// For work that commits a retry charge before the write it pays for: without
    /// this, a waiter takes the holder between the two passes, the write is refused
    /// and the charge is spent on an attempt that never started. Each pass has its
    /// own full deadline, so a holder waiter now waits at most for both passes.
    /// A refusal or an error of the first operation returns the holder as `run` does.
    /// When the connection dies between the passes, the second one fails as
    /// unavailable and the committed charge stays spent.
    pub(super) async fn run_then_keep<T, E, C, F>(
        self,
        context: &mut C,
        operation: F,
    ) -> Result<Result<(T, FinalSemanticPass), E>, DurabilityError>
    where
        T: Send,
        E: Send,
        C: Send,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
                &'a mut C,
            ) -> Pin<
                Box<dyn Future<Output = Result<Result<T, E>, DurabilityError>> + Send + 'a>,
            > + Send,
    {
        let SemanticPassReturn { mut pass, result } =
            self.run_before_pool_return(context, operation).await;
        match result {
            Ok(Ok(value)) => {
                pass.deadline = pass.budget.deadline();
                pass.owner.finished = false;
                Ok(Ok((value, FinalSemanticPass(pass))))
            }
            Ok(Err(refusal)) => pass.return_result(Ok(Err(refusal))).await,
            Err(error) => pass.return_result(Err(error)).await,
        }
    }

    /// Lets an owner release volatile guards before observing SQLx's return ping.
    pub async fn run_before_pool_return<T, C, F>(
        mut self,
        context: &mut C,
        operation: F,
    ) -> SemanticPassReturn<T>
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
        // Dropped before the holder when this pass is cancelled inside its operation.
        let unsettled = self.lane.as_ref().map_or_else(
            || holder_recovery::UnsettledWrites::new(&self.recovery),
            holder_recovery::UnsettledWrites::lane,
        );
        let keys = self.keys.clone();
        let commits = holder_commits();
        let future = tokio::time::timeout_at(
            self.deadline,
            pass_locks::owned(keys, operation(&mut self.holder, self.deadline, context)),
        );
        #[cfg(any(test, feature = "test-support"))]
        let future = STORE_COMMIT_ACK_SITE.scope(self.owner.caller, future);
        let completed = if let Some(hold) = &mut self.owner.measurement {
            hold.dispatch = self.owner.issued.elapsed();
            hold.observe(future).await
        } else {
            future.await
        };
        let result = match completed {
            Ok(result) => result,
            Err(_) => Err(DurabilityError::RootPassDeadlineExceeded),
        };
        if !matches!(
            result,
            Err(DurabilityError::CommitOutcomeUnknown | DurabilityError::RootPassDeadlineExceeded)
        ) {
            unsettled.settled();
        }
        if matches!(
            result,
            Err(DurabilityError::RootPassDeadlineExceeded
                | DurabilityError::Database(super::SqlxFailureClass::RetryableStatement))
        ) && holder_commits() == commits
        {
            note_refused_statement();
        }
        self.owner.finished = true;
        SemanticPassReturn { pass: self, result }
    }

    async fn return_result<T>(
        mut self,
        result: Result<T, DurabilityError>,
    ) -> Result<T, DurabilityError> {
        let held = self.owner.issued.elapsed();
        let deadline_exceeded = matches!(&result, Err(DurabilityError::RootPassDeadlineExceeded));
        if deadline_exceeded || held >= SLOW_PASS_REPORT {
            // The text line stays until node boot's run.sh selects the event instead (LOGDBG-C).
            eprintln!(
                "DURABILITY_PASS_SLOW caller={} held_ms={} deadline_exceeded={deadline_exceeded}",
                self.owner.caller,
                held.as_millis(),
            );
            self.owner
                .emit(pass_slow_line(self.owner.caller, held, deadline_exceeded));
        }

        if matches!(&result, Err(DurabilityError::CommitOutcomeUnknown)) {
            eprintln!(
                "DURABILITY_PASS_RETIRED caller={} reason=commit_outcome_unknown",
                self.owner.caller
            );
            // The holder stays checked out until the drain below closes it, so the
            // root is neither ready nor empty meanwhile: record recovery demand now.
            if self.lane.is_none() {
                self.recovery.requested.store(true, Ordering::Release);
            }
            let mut holder = self.holder;
            let _runtime_guard = self.runtime.handle().map(tokio::runtime::Handle::enter);
            drop(oteryn_task_supervisor::spawn_lifecycle_supervised(
                "durability-holder-ambiguous-return",
                None,
                async move {
                    // Drain a surviving transport without exposing this holder again.
                    // Dropping an unresponsive socket leaves PostgreSQL to finish COMMIT.
                    holder.close_on_drop();
                    let deadline = TokioInstant::now() + DB_PASS_DEADLINE;
                    let _ = tokio::time::timeout_at(deadline, async {
                        let _ = sqlx::Connection::ping(&mut *holder).await;
                        let _ = holder.close().await;
                    })
                    .await;
                },
            ));
            return result;
        }

        // SQLx takes a system-clock deadline, so transfer only the remaining budget.
        let release_deadline = Instant::now()
            + self
                .deadline
                .saturating_duration_since(TokioInstant::now())
                .max(HOLDER_RELEASE_FLOOR);
        let started = Instant::now();
        let cleanup = self.holder.return_to_pool_observed_until(release_deadline);
        let returned = {
            let _runtime_guard = self.runtime.handle().map(tokio::runtime::Handle::enter);
            oteryn_task_supervisor::spawn_lifecycle_supervised(
                "durability-holder-return",
                None,
                cleanup,
            )
        };
        let disposition = returned.await;
        if let Some(hold) = &mut self.owner.measurement {
            hold.return_time = started.elapsed();
        }
        match disposition.map_err(|_| DurabilityError::RootTaskFailed)? {
            PoolConnectionReturnDisposition::ReturnedToIdle => result,
            PoolConnectionReturnDisposition::RetiredClosed => {
                eprintln!(
                    "DURABILITY_PASS_RETIRED caller={} reason=closed",
                    self.owner.caller
                );
                result
            }
            PoolConnectionReturnDisposition::NoEvidence => {
                eprintln!(
                    "DURABILITY_PASS_RETIRED caller={} reason=no_evidence",
                    self.owner.caller
                );
                Err(DurabilityError::InvalidStoredState)
            }
        }
    }
}

pub async fn begin_semantic_transaction<'a>(
    holder: &'a mut sqlx::PgConnection,
    deadline: TokioInstant,
) -> Result<Transaction<'a, Postgres>, DurabilityError> {
    begin_transaction(holder, deadline, None).await
}

/// Scheduled work yields on SQL locks while retaining its fences.
pub(super) async fn begin_background_sensitive_transaction<'a>(
    holder: &'a mut PoolConnection<Postgres>,
    deadline: TokioInstant,
) -> Result<Transaction<'a, Postgres>, DurabilityError> {
    let transaction = begin_semantic_transaction(holder, deadline);
    if is_background_holder() {
        PERIODIC_LOCK_BUDGET.scope((), transaction).await
    } else {
        transaction.await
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

/// The protected census must see writers that committed before lock acquisition.
pub(super) async fn begin_sculpture_observation<'a>(
    holder: &'a mut PoolConnection<Postgres>,
    deadline: TokioInstant,
) -> Result<Transaction<'a, Postgres>, DurabilityError> {
    let mut tx = begin_transaction(
        holder,
        deadline,
        Some("BEGIN ISOLATION LEVEL READ COMMITTED READ ONLY"),
    )
    .await?;
    bound_periodic_lock_wait(&mut tx).await?;
    Ok(tx)
}

/// PostgreSQL's smallest nonzero lock timeout also covers locks acquired inside
/// security-definer functions and triggers, where callers cannot append NOWAIT.
/// [`DurabilityError::Unavailable`] for a refusal inside a pass, whose cause goes to the log.
#[track_caller]
pub(super) fn pass_refused(cause: &dyn std::fmt::Debug) -> DurabilityError {
    let at = std::panic::Location::caller();
    let cause: String = format!("{cause:?}").chars().take(160).collect();
    oteryn_error_codes::emit(
        DIAGNOSTIC_PROCESS,
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "durability",
            "pass_refused",
        )
        .field(
            "at",
            oteryn_error_codes::FieldValue::Owned(format!("{}:{}", at.file(), at.line())),
        )
        .field("cause", oteryn_error_codes::FieldValue::Owned(cause)),
    );
    DurabilityError::Unavailable
}

pub(super) async fn bound_periodic_lock_wait(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<(), DurabilityError> {
    sqlx::query("SET LOCAL lock_timeout = '1ms'")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub async fn begin_transaction<'a>(
    holder: &'a mut sqlx::PgConnection,
    deadline: TokioInstant,
    begin_sql: Option<&'static str>,
) -> Result<Transaction<'a, Postgres>, DurabilityError> {
    let mut span = oteryn_error_codes::Span::start(
        oteryn_error_codes::Level::Debug,
        "durability",
        "db_tx",
        None,
    )
    // Thousands of these end each minute: a slow or failed one still warns.
    .with_end_level(oteryn_error_codes::Level::Debug)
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
                holder.begin_with(sql).await
            } else {
                holder.begin().await
            }
        })
        .await
        .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        pass_locks::transaction_began();

        let remaining = deadline.saturating_duration_since(TokioInstant::now());
        if remaining.is_zero() {
            return Err(DurabilityError::RootPassDeadlineExceeded);
        }
        let millis = u64::try_from(remaining.as_millis().max(1))
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?;
        let timeout_value = format!("{millis}ms");
        let lock_timeout_value = format!(
            "{}ms",
            postgres_lock_timeout_millis(deadline, TokioInstant::now())?
        );
        let lock_timeout = if PERIODIC_LOCK_BUDGET.try_with(|()| ()).is_ok() {
            "1ms"
        } else {
            &lock_timeout_value
        };
        tokio::time::timeout_at(
            deadline,
            // Bound the whole transaction, COMMIT included, here and only here: a
            // caller's transaction_timeout no longer than the pass deadline keeps its
            // timer from BEGIN; otherwise the timer restarts (disable, then arm) at the
            // pass deadline. The inner set_config runs first as the outer's argument.
            sqlx::query(
                "SELECT set_config('transaction_timeout', CASE \
                     WHEN set_config('transaction_timeout', CASE WHEN caller BETWEEN 1 AND $3 \
                         THEN caller::text || 'ms' ELSE '0' END, true) IS NULL THEN NULL \
                     WHEN caller BETWEEN 1 AND $3 THEN caller::text || 'ms' \
                     ELSE $3::text || 'ms' END, true), \
                 set_config('statement_timeout', $1, true), \
                 set_config('idle_in_transaction_session_timeout', $1, true), \
                 set_config('lock_timeout', $2, true) \
                 FROM (SELECT setting::bigint AS caller FROM pg_catalog.pg_settings \
                       WHERE name = 'transaction_timeout') AS current",
            )
            .bind(&timeout_value)
            .bind(lock_timeout)
            .bind(i64::try_from(millis).map_err(|_| DurabilityError::RootPassDeadlineExceeded)?)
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

fn postgres_lock_timeout_millis(
    pass_deadline: TokioInstant,
    now: TokioInstant,
) -> Result<u64, DurabilityError> {
    u64::try_from(
        pass_deadline
            .saturating_duration_since(now)
            .as_millis()
            .max(1),
    )
    .map_err(|_| DurabilityError::RootPassDeadlineExceeded)
}

/// Read a terminal command receipt with no row locks. A lookup projects
/// `uuid_send(character_id) AS character` and binds session and command as
/// parameters $1 and $2. Keep conflicts distinct from an absent command.
pub(super) async fn read_command_receipt(
    connection: &mut sqlx::PgConnection,
    query: &'static str,
    command: crate::foundation::CommandRef,
    character: crate::domain::CharacterId,
) -> Result<Option<(bool, sqlx::postgres::PgRow)>, sqlx::Error> {
    use sqlx::Row as _;

    sqlx::query(query)
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string())
        .fetch_optional(connection)
        .await?
        .map(|row| {
            let matches_character = row.try_get::<Vec<u8>, _>("character")? == character.as_bytes();
            Ok((matches_character, row))
        })
        .transpose()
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
    if TokioInstant::now() >= deadline {
        return Err(DurabilityError::RootPassDeadlineExceeded);
    }
    // Store tracks an issued write attempt even if the server later rejects
    // the transaction before COMMIT. The wire boundary has its own deadline.
    let _ = STORE_COMMAND_ISSUED.try_with(|(command, issued)| issued(*command));
    #[cfg(any(test, feature = "test-support"))]
    let transaction = if STORE_COMMAND_ISSUED.try_with(|_| ()).is_ok() {
        tokio::time::timeout_at(deadline, wait_at_store_commit(transaction))
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??
    } else {
        transaction
    };
    commit_holder_transaction(transaction, deadline).await?;
    #[cfg(any(test, feature = "test-support"))]
    if STORE_COMMAND_ISSUED.try_with(|_| ()).is_ok()
        && STORE_COMMIT_ACK_FILTER
            .try_with(|suffix| {
                STORE_COMMIT_ACK_SITE.try_with(|site| site.file().ends_with(suffix)) == Ok(true)
            })
            .unwrap_or(true)
        && LOSE_STORE_COMMIT_ACK.try_with(|armed| armed.replace(false)) == Ok(true)
    {
        return Err(DurabilityError::CommitOutcomeUnknown);
    }
    Ok(())
}

/// Store retrieval observation shares the COMMIT deadline/issuance boundary.
pub(super) async fn commit_store_retrieval_transaction(
    transaction: Transaction<'_, Postgres>,
    deadline: TokioInstant,
    command: crate::foundation::CommandRef,
) -> Result<(), DurabilityError> {
    if TokioInstant::now() >= deadline {
        return Err(DurabilityError::RootPassDeadlineExceeded);
    }
    house_command_commit_issued(command);
    let _ = STORE_COMMAND_ISSUED.try_with(|(command, issued)| issued(*command));
    commit_holder_transaction(transaction, deadline).await?;
    Ok(())
}

tokio::task_local! {
    static STORE_COMMAND_ISSUED: (crate::foundation::CommandRef, fn(crate::foundation::CommandRef));
    static HOUSE_COMMAND_ISSUED: fn(crate::foundation::CommandRef);
}

/// Observe Store writes without treating successful receipt reads as issuance.
pub async fn observe_store_command_commit<F: Future>(
    command: crate::foundation::CommandRef,
    issued: fn(crate::foundation::CommandRef),
    operation: F,
) -> F::Output {
    STORE_COMMAND_ISSUED
        .scope((command, issued), operation)
        .await
}

/// Observe the write boundary of the House command that owns this operation.
pub async fn observe_house_command_commit<F: Future>(
    issued: fn(crate::foundation::CommandRef),
    operation: F,
) -> F::Output {
    HOUSE_COMMAND_ISSUED.scope(issued, operation).await
}

pub(super) fn house_command_commit_issued(command: crate::foundation::CommandRef) {
    let _ = HOUSE_COMMAND_ISSUED.try_with(|issued| issued(command));
}

pub(super) fn house_command_ordinal_issued(
    session: crate::foundation::GameSessionId,
    ordinal: u64,
) {
    if let Ok(id) = crate::foundation::CommandId::new(ordinal) {
        house_command_commit_issued(crate::foundation::CommandRef::new(session, id));
    }
}

/// Finish a pass that did not mutate durable state. This also permits reads that
/// take locks and therefore cannot use a PostgreSQL READ ONLY transaction.
pub(super) async fn commit_semantic_read(
    transaction: Transaction<'_, Postgres>,
    deadline: TokioInstant,
) -> Result<(), DurabilityError> {
    commit_holder_transaction(transaction, deadline).await?;
    update_holder_use(|used| used.read_commits = used.read_commits.saturating_add(1));
    Ok(())
}

/// Finish a pass that recorded only an observation which every repetition of the caller records
/// again. No command result depends on it, so it does not stop a refused command from repeating.
pub(super) async fn commit_semantic_observation(
    transaction: Transaction<'_, Postgres>,
    deadline: TokioInstant,
) -> Result<(), DurabilityError> {
    commit_semantic_read(transaction, deadline).await
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static STALL_COMMIT_RESPONSE: std::cell::Cell<CommitStall>;
    static LOSE_COMMIT_TRANSPORT: Arc<AtomicBool>;
    static LOSE_STORE_COMMIT_ACK: std::cell::Cell<bool>;
    static STORE_COMMIT_ACK_FILTER: &'static str;
    static STORE_COMMIT_ACK_SITE: Site;
    static STALL_FOOD_MINT_RESPONSE: std::cell::Cell<bool>;
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static PASSES: Arc<AtomicU64>;
}

/// Counts the root holder checkouts that `operation` makes on its own task. A pass that a
/// spawned task takes is not counted, so a zero needs a cold control on the same path.
#[cfg(any(test, feature = "test-support"))]
pub async fn observe_passes<F: Future>(operation: F) -> (F::Output, u64) {
    let passes = Arc::new(AtomicU64::new(0));
    let output = PASSES.scope(Arc::clone(&passes), operation).await;
    (output, passes.load(Ordering::Relaxed))
}

/// Arm the Inbox delivery COMMIT only, excluding purchase receipt and mint preparation.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_stalled_food_mint_response<F: Future>(operation: F) -> (F::Output, bool) {
    STALL_FOOD_MINT_RESPONSE
        .scope(std::cell::Cell::new(false), async {
            let result = operation.await;
            (result, STALL_FOOD_MINT_RESPONSE.with(std::cell::Cell::get))
        })
        .await
}

#[cfg(any(test, feature = "test-support"))]
pub(super) async fn commit_food_mint_for_test<F: Future>(commit: F) -> F::Output {
    if STALL_FOOD_MINT_RESPONSE.try_with(|_| ()).is_ok() {
        let (result, stalled) = with_stalled_commit_response(commit).await;
        STALL_FOOD_MINT_RESPONSE.with(|reached| reached.set(stalled));
        result
    } else {
        commit.await
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy)]
enum CommitStall {
    EveryCommit { reached: bool },
    After(usize),
    Finished,
}

/// Withhold a successful COMMIT response until the pass deadline cancels it.
/// The flag reports whether the operation reached the injected stall.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_stalled_commit_response<F: Future>(operation: F) -> (F::Output, bool) {
    with_commit_stall(CommitStall::EveryCommit { reached: false }, operation).await
}

/// Withhold one successful COMMIT response after `skip` ordinary commits.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_single_stalled_commit_response<F: Future>(
    skip: usize,
    operation: F,
) -> (F::Output, bool) {
    with_commit_stall(CommitStall::After(skip), operation).await
}

#[cfg(any(test, feature = "test-support"))]
async fn with_commit_stall<F: Future>(stall: CommitStall, operation: F) -> (F::Output, bool) {
    STALL_COMMIT_RESPONSE
        .scope(std::cell::Cell::new(stall), async {
            let result = operation.await;
            let reached = STALL_COMMIT_RESPONSE.with(|stall| {
                matches!(
                    stall.get(),
                    CommitStall::EveryCommit { reached: true } | CommitStall::Finished
                )
            });
            (result, reached)
        })
        .await
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static STORE_COMMIT_BARRIER: std::cell::Cell<Option<(tokio::sync::oneshot::Sender<i32>, tokio::sync::oneshot::Receiver<()>)>>;
}

/// Pause the next Store write with its PostgreSQL transaction still open.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_store_write_commit_barrier<F: Future>(
    entered: tokio::sync::oneshot::Sender<i32>,
    release: tokio::sync::oneshot::Receiver<()>,
    operation: F,
) -> F::Output {
    STORE_COMMIT_BARRIER
        .scope(std::cell::Cell::new(Some((entered, release))), operation)
        .await
}

#[cfg(any(test, feature = "test-support"))]
async fn wait_at_store_commit(
    mut transaction: Transaction<'_, Postgres>,
) -> Result<Transaction<'_, Postgres>, sqlx::Error> {
    if let Ok(Some((entered, release))) = STORE_COMMIT_BARRIER.try_with(std::cell::Cell::take) {
        let pid = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *transaction)
            .await?;
        let _ = entered.send(pid);
        let _ = release.await;
    }
    Ok(transaction)
}

/// Lose the acknowledgement after an actual Store write COMMIT succeeds.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_store_commit_ack_loss<F: Future>(operation: F) -> (F::Output, bool) {
    LOSE_STORE_COMMIT_ACK
        .scope(std::cell::Cell::new(true), async {
            let result = operation.await;
            (result, !LOSE_STORE_COMMIT_ACK.with(std::cell::Cell::get))
        })
        .await
}

/// Target the writer's pass when connection setup also commits transactions.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_store_commit_ack_loss_at<F: Future>(
    caller_suffix: &'static str,
    operation: F,
) -> (F::Output, bool) {
    STORE_COMMIT_ACK_FILTER
        .scope(caller_suffix, with_store_commit_ack_loss(operation))
        .await
}

/// Inject a transport failure at the next armed COMMIT write boundary.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_commit_transport_loss<F: Future>(
    armed: Arc<AtomicBool>,
    operation: F,
) -> F::Output {
    LOSE_COMMIT_TRANSPORT.scope(armed, operation).await
}

/// Takes the caller's armed COMMIT faults into a read that runs as its own task. The slot holds
/// the state of the stall when the read ended, for the caller's own report.
#[cfg(any(test, feature = "test-support"))]
fn carry_commit_faults<F: Future>(
    read: F,
) -> (
    impl Future<Output = F::Output>,
    Arc<std::sync::Mutex<Option<CommitStall>>>,
) {
    let lose = LOSE_COMMIT_TRANSPORT.try_with(Arc::clone).ok();
    let stall = STALL_COMMIT_RESPONSE.try_with(std::cell::Cell::get).ok();
    let ended = Arc::new(std::sync::Mutex::new(None));
    let slot = Arc::clone(&ended);
    let carried = async move {
        let read = async move {
            let Some(stall) = stall else {
                return read.await;
            };
            STALL_COMMIT_RESPONSE
                .scope(std::cell::Cell::new(stall), async move {
                    let output = read.await;
                    if let Ok(mut ended) = slot.lock() {
                        *ended = Some(STALL_COMMIT_RESPONSE.with(std::cell::Cell::get));
                    }
                    output
                })
                .await
        };
        match lose {
            Some(armed) => LOSE_COMMIT_TRANSPORT.scope(armed, read).await,
            None => read.await,
        }
    };
    (carried, ended)
}

async fn commit_transaction(transaction: Transaction<'_, Postgres>) -> Result<(), sqlx::Error> {
    #[cfg(any(test, feature = "test-support"))]
    if LOSE_COMMIT_TRANSPORT.try_with(|armed| armed.swap(false, Ordering::AcqRel)) == Ok(true) {
        // Dropping the transaction rolls back its staged writes. The real
        // COMMIT error path then classifies the loss and retires the holder.
        return Err(sqlx::Error::Io(std::io::ErrorKind::ConnectionReset.into()));
    }
    transaction.commit().await?;
    #[cfg(any(test, feature = "test-support"))]
    if STALL_COMMIT_RESPONSE
        .try_with(|stall| match stall.get() {
            CommitStall::EveryCommit { .. } => {
                stall.set(CommitStall::EveryCommit { reached: true });
                true
            }
            CommitStall::After(0) => {
                stall.set(CommitStall::Finished);
                true
            }
            CommitStall::After(skip) => {
                stall.set(CommitStall::After(skip - 1));
                false
            }
            CommitStall::Finished => false,
        })
        .unwrap_or(false)
    {
        std::future::pending::<()>().await;
    }
    Ok(())
}

/// Preserve the SQLSTATE for callers whose public reply distinguishes known
/// rejections. A failure before issuance cannot be an ambiguous COMMIT.
pub enum HolderCommitError {
    BeforeCommit(DurabilityError),
    Commit(sqlx::Error),
    OutcomeUnknown,
}

impl From<HolderCommitError> for DurabilityError {
    fn from(error: HolderCommitError) -> Self {
        match error {
            HolderCommitError::BeforeCommit(error) => error,
            HolderCommitError::Commit(error) => Self::from_commit_error(error),
            HolderCommitError::OutcomeUnknown => Self::CommitOutcomeUnknown,
        }
    }
}

pub async fn commit_holder_transaction(
    transaction: Transaction<'_, Postgres>,
    deadline: TokioInstant,
) -> Result<(), HolderCommitError> {
    commit_holder_transaction_with_peer(transaction, deadline, std::future::pending()).await
}

/// Observe peer closure while COMMIT is still unissued.
pub async fn commit_holder_transaction_with_peer(
    transaction: Transaction<'_, Postgres>,
    deadline: TokioInstant,
    peer_closed: impl Future<Output = ()>,
) -> Result<(), HolderCommitError> {
    let expired = || HolderCommitError::BeforeCommit(DurabilityError::RootPassDeadlineExceeded);
    if pass_locks::writes_unlocked() {
        return Err(HolderCommitError::BeforeCommit(
            DurabilityError::InvalidConfiguration,
        ));
    }
    if TokioInstant::now() >= deadline {
        return Err(expired());
    }
    // The transaction bound armed at BEGIN ends a blocked COMMIT on the server by
    // the pass deadline and is never re-armed here. The budget is sampled now, with
    // no query in between, and this client stops waiting one grace earlier, so it
    // reports the outcome before the server ends the COMMIT.
    tokio::select! {
        biased;
        () = peer_closed => return Err(HolderCommitError::BeforeCommit(DurabilityError::Unavailable)),
        () = std::future::ready(()) => {}
    }
    let Some(wait_until) = deadline.checked_sub(COMMIT_SERVER_GRACE) else {
        return Err(expired());
    };
    issue_holder_commit(wait_until, || commit_transaction(transaction)).await
}

async fn issue_holder_commit<Fut>(
    deadline: TokioInstant,
    send: impl FnOnce() -> Fut,
) -> Result<(), HolderCommitError>
where
    Fut: Future<Output = Result<(), sqlx::Error>>,
{
    if TokioInstant::now() >= deadline {
        return Err(HolderCommitError::BeforeCommit(
            DurabilityError::RootPassDeadlineExceeded,
        ));
    }
    update_holder_use(|used| used.commits = used.commits.saturating_add(1));
    // Enter the potentially sent phase before polling the first COMMIT write.
    tokio::time::timeout_at(deadline, send())
        .await
        .map_err(|_| HolderCommitError::OutcomeUnknown)?
        .map_err(HolderCommitError::Commit)?;
    write_figures::committed();
    Ok(())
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
mod serial_sites_tests;

#[cfg(test)]
#[test]
fn holder_checkout_drops_diagnostics_before_init_without_spawning_or_blocking() {
    let (done, completed) = sync_channel(1);
    let worker = std::thread::spawn(move || {
        let reports = OnceLock::new();
        let report = || {
            let now = Instant::now();
            let wait = PendingWait {
                waiter: std::panic::Location::caller(),
                background: false,
                first: now,
                last: now,
                attempts: 1,
                owners: Vec::new(),
            };
            (wait, HOLDER_WAIT_REPORT, None)
        };
        try_send_holder_wait(&reports, report());
        assert!(reports.get().is_none());

        let (sender, receiver) = sync_channel(1);
        reports.get_or_init(|| {
            try_send_holder_wait(&reports, report());
            Some(sender)
        });
        assert!(receiver.try_recv().is_err());
        try_send_holder_wait(&reports, report());
        try_send_holder_wait(&reports, report());
        assert_eq!(receiver.try_iter().count(), 1);
        assert!(done.send(()).is_ok());
    });
    assert!(completed.recv_timeout(Duration::from_secs(5)).is_ok());
    assert!(worker.join().is_ok());
}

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
    if let Some(keys) = pass_locks::shared_keys() {
        // The locks below come after those of the pass, so an owner that it did not name would
        // be taken out of order.
        let owners = [
            pass_locks::PassKey::account(identity.account_id()),
            Some(pass_locks::PassKey::Character(
                *identity.character_id().as_bytes(),
            )),
            Some(pass_locks::PassKey::scope(identity.runtime_scope())),
        ];
        if !owners
            .iter()
            .all(|owner| owner.is_some_and(|owner| keys.contains(&owner)))
        {
            return Err(DurabilityError::InvalidConfiguration);
        }
    }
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
    let mut physical: Vec<i64> = keys
        .into_iter()
        .map(|(domain, key)| pass_locks::lock_bucket(domain, &key))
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
///
/// In a shared pass the lock leaves other shared passes alone and the locks of the owners of
/// this pass follow it (see [`pass_locks`]).
pub(super) async fn lock_admission_relations(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<(), DurabilityError> {
    let started = Instant::now();
    let locked = if let Some(keys) = pass_locks::shared_keys() {
        pass_locks::lock_shared(transaction, &keys, SHARED_ADMISSION_RELATIONS_LOCK).await
    } else {
        // Lexical order, complete current ledger. Immediate FK/unique/index work on
        // these relations cannot introduce a new competing writer/row lock after L.
        sqlx::query(ADMISSION_RELATIONS_LOCK)
            .execute(&mut **transaction)
            .await
            .map(drop)
            .map_err(DurabilityError::from)
    };
    write_figures::locks_answered(started);
    locked
}

/// Waits until every session-fenced writer of `session` has committed or rolled back, so that a
/// receipt missing afterwards proves the command did not commit.
///
/// The recovery fence alone proves nothing: its writers share it. A writer holds either the
/// admission relations or its session row `FOR SHARE` until it ends; this row lock conflicts with
/// both. Take it after `assert_recovery_fence` and before reading the receipt.
pub async fn lock_session_writers(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: crate::foundation::GameSessionId,
) -> Result<(), DurabilityError> {
    sqlx::query(
        "SELECT 1 FROM game_durability_reconnect_sessions \
          WHERE game_session_id=encode($1,'hex')::uuid FOR NO KEY UPDATE",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_optional(&mut **transaction)
    .await?;
    Ok(())
}

/// The same fence for an advisory read which can be retried on the next tick.
pub(super) async fn try_lock_admission_relations(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<(), DurabilityError> {
    // Both parts are fixed SQL; no caller input enters the lock statement.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "{ADMISSION_RELATIONS_LOCK} NOWAIT"
    )))
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

/// The admission relations in lexical order, locked in one mode.
macro_rules! lock_admission_relations_in {
    ($mode:literal) => {
        concat!(
            "LOCK TABLE \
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
             IN ",
            $mode,
            " MODE"
        )
    };
}

/// The lock of [`lock_admission_relations`].
const ADMISSION_RELATIONS_LOCK: &str = lock_admission_relations_in!("EXCLUSIVE");
/// The lock of a shared pass: it conflicts with the lock above and not with itself.
const SHARED_ADMISSION_RELATIONS_LOCK: &str = lock_admission_relations_in!("ROW EXCLUSIVE");

#[test]
fn soulpit_retry_measurements_reset_after_acquisition() {
    let mut retry = holder_metrics::SoulpitHolderRetry::new("test_owner");
    retry.outcome(false);
    retry.attempt();
    retry.outcome(false);
    retry.attempt();
    retry.outcome(true);
    retry.attempt();
    retry.outcome(true);
    assert_eq!(
        holder_metrics::retry_totals_for_test(retry.tag()),
        (1, 2, 2)
    );
}
