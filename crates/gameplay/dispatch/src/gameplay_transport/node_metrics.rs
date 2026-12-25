//! Timing of the node's primary Channel: completed source-owner ticks, the wait and hold time
//! of the Channel runtime lock by a fixed set of callers, whole polls of the gameplay
//! listener, and the frames of its socket tasks.
//!
//! The lock, listener and socket figures are taken only while the `[metrics]` endpoint is
//! configured. Otherwise a measured place costs one relaxed load. They are counted in atomics,
//! without an allocation or a lock, over a window of about ten seconds; the end of a window
//! writes one `runtime_load` line and publishes its figures to the endpoint.

use oteryn_error_codes::{
    FieldValue, Level, Line,
    metrics::{Histogram, Registry},
};
use std::fmt::Write as _;
use std::ops::{Deref, DerefMut};
use std::sync::{
    Arc, Mutex, OnceLock, PoisonError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::MutexGuard;

static LAST_TICK_NS: AtomicU64 = AtomicU64::new(0);

/// Elapsed time of the latest completed primary-Channel source-owner tick.
#[must_use]
pub fn last_channel_tick_time() -> Option<Duration> {
    LAST_TICK_NS
        .load(Ordering::Relaxed)
        .checked_sub(1)
        .map(Duration::from_nanos)
}

pub(super) fn record_channel_tick(elapsed: Duration) {
    static TICKS: OnceLock<Arc<Histogram>> = OnceLock::new();
    let histogram =
        TICKS.get_or_init(|| Registry::global().histogram("channel_source_tick_ms", &[]));
    histogram.observe(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
    let nanos = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
    LAST_TICK_NS.store(nanos.saturating_add(1), Ordering::Relaxed);
}

/// How long one window of the lock and listener times lasts at least.
const LOAD_WINDOW: Duration = Duration::from_secs(10);

static LOAD: Load = Load::new();

/// The callers of the Channel runtime lock that are measured by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RuntimeUser {
    /// The creature pass: spawns, thinks and swings.
    Monsters,
    /// The auto-attack pass of the players, with the spell, door and attack locks.
    Attack,
    /// The combat state of one player, with the spell and attack locks.
    Combat,
    /// Every caller of the shared runtime and spell-state helper.
    Spells,
    /// What one player sees: the entities near it and its own position.
    View,
    /// A step of a player: its start and the publication of its result.
    Step,
    /// The periodic conditions of one player.
    Conditions,
}

impl RuntimeUser {
    const ALL: [Self; 7] = [
        Self::Monsters,
        Self::Attack,
        Self::Combat,
        Self::Spells,
        Self::View,
        Self::Step,
        Self::Conditions,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Monsters => "monsters",
            Self::Attack => "attack",
            Self::Combat => "combat",
            Self::Spells => "spells",
            Self::View => "view",
            Self::Step => "step",
            Self::Conditions => "conditions",
        }
    }
}

/// Eight parts of each power of two, so a figure is at most 12.5 percent below the time.
const PARTS_BITS: u32 = 3;
const PARTS: usize = 1 << PARTS_BITS;
/// The last bucket starts above one hour in microseconds.
const BUCKETS: usize = 32 * PARTS;

fn bucket_of(micros: u64) -> usize {
    let bits = u64::BITS - micros.leading_zeros();
    let cut = bits.saturating_sub(PARTS_BITS + 1);
    // Below 16 the value is its own bucket; above it each power of two has eight.
    let index = u64::from(cut) * PARTS as u64 + (micros >> cut);
    usize::try_from(index).map_or(BUCKETS - 1, |index| index.min(BUCKETS - 1))
}

/// The smallest time of a bucket, in microseconds.
fn bucket_floor(index: usize) -> u64 {
    let cut = (index / PARTS).saturating_sub(1);
    let kept = index - cut * PARTS;
    (kept as u64) << cut
}

/// The times of one window, counted without a lock.
struct Times {
    counts: [AtomicU64; BUCKETS],
    total_us: AtomicU64,
    max_us: AtomicU64,
}

impl Times {
    const fn new() -> Self {
        Self {
            counts: [const { AtomicU64::new(0) }; BUCKETS],
            total_us: AtomicU64::new(0),
            max_us: AtomicU64::new(0),
        }
    }

    fn add(&self, time: Duration) {
        let micros = u64::try_from(time.as_micros()).unwrap_or(u64::MAX);
        if let Some(count) = self.counts.get(bucket_of(micros)) {
            count.fetch_add(1, Ordering::Relaxed);
        }
        self.total_us.fetch_add(micros, Ordering::Relaxed);
        self.max_us.fetch_max(micros, Ordering::Relaxed);
    }

    /// The figures since the last call, which starts the next window.
    fn take(&self) -> Figures {
        let counts = self
            .counts
            .each_ref()
            .map(|count| count.swap(0, Ordering::Relaxed));
        let count: u64 = counts.iter().sum();
        let percentile = |percent: u64| {
            let rank = u64::div_ceil(count * percent, 100).max(1);
            let mut seen = 0;
            counts
                .iter()
                .position(|count| {
                    seen += count;
                    seen >= rank
                })
                .map_or(0, bucket_floor)
        };
        Figures {
            count,
            p50_us: percentile(50),
            p99_us: percentile(99),
            max_us: self.max_us.swap(0, Ordering::Relaxed),
            total_us: self.total_us.swap(0, Ordering::Relaxed),
        }
    }
}

/// What one window of times came to, in microseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Figures {
    count: u64,
    p50_us: u64,
    p99_us: u64,
    max_us: u64,
    total_us: u64,
}

impl Figures {
    fn values(self) -> [(&'static str, u64); 5] {
        [
            ("count", self.count),
            ("p50_us", self.p50_us),
            ("p99_us", self.p99_us),
            ("max_us", self.max_us),
            ("total_us", self.total_us),
        ]
    }
}

/// One finished window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Window {
    millis: u64,
    connections: u64,
    listener: Figures,
    sockets: Traffic,
    wait: [Figures; RuntimeUser::ALL.len()],
    hold: [Figures; RuntimeUser::ALL.len()],
}

/// What all socket tasks moved in one window.
struct Sockets {
    frames_in: AtomicU64,
    bytes_in: AtomicU64,
    bytes_out: AtomicU64,
    /// Frames that found the queue of their client full and waited.
    queue_full: AtomicU64,
    /// From queueing a frame to the end of its socket write, once for each frame.
    written: Times,
}

impl Sockets {
    const fn new() -> Self {
        Self {
            frames_in: AtomicU64::new(0),
            bytes_in: AtomicU64::new(0),
            bytes_out: AtomicU64::new(0),
            queue_full: AtomicU64::new(0),
            written: Times::new(),
        }
    }

    fn take(&self) -> Traffic {
        Traffic {
            frames_in: self.frames_in.swap(0, Ordering::Relaxed),
            bytes_in: self.bytes_in.swap(0, Ordering::Relaxed),
            bytes_out: self.bytes_out.swap(0, Ordering::Relaxed),
            queue_full: self.queue_full.swap(0, Ordering::Relaxed),
            written: self.written.take(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Traffic {
    frames_in: u64,
    bytes_in: u64,
    bytes_out: u64,
    queue_full: u64,
    written: Figures,
}

impl Traffic {
    fn counts(self) -> [(&'static str, u64); 4] {
        [
            ("socket_frames_in", self.frames_in),
            ("socket_bytes_in", self.bytes_in),
            ("socket_bytes_out", self.bytes_out),
            ("socket_queue_full", self.queue_full),
        ]
    }
}

struct Load {
    enabled: AtomicBool,
    /// Milliseconds from [`started`] to the begin of the window; zero before the first one.
    window_from: AtomicU64,
    listener: Times,
    sockets: Sockets,
    wait: [Times; RuntimeUser::ALL.len()],
    hold: [Times; RuntimeUser::ALL.len()],
    /// Written once in a window and read by a scrape, never on a measured path.
    last: Mutex<Option<Window>>,
}

impl Load {
    const fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            window_from: AtomicU64::new(0),
            listener: Times::new(),
            sockets: Sockets::new(),
            wait: [const { Times::new() }; RuntimeUser::ALL.len()],
            hold: [const { Times::new() }; RuntimeUser::ALL.len()],
            last: Mutex::new(None),
        }
    }

    fn start(&self) -> Option<Instant> {
        self.enabled.load(Ordering::Relaxed).then(Instant::now)
    }

    fn wait_runtime(&'static self, user: RuntimeUser) -> RuntimeWait {
        RuntimeWait {
            load: self,
            user,
            since: self.start(),
        }
    }

    fn socket_read(&self, frames: u64, bytes: usize) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        self.sockets.frames_in.fetch_add(frames, Ordering::Relaxed);
        self.sockets.bytes_in.fetch_add(bytes, Ordering::Relaxed);
    }

    /// `queued` has no entry for a frame that was queued while nothing was measured.
    fn socket_written(&self, bytes: usize, queued: &[Instant]) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        self.sockets.bytes_out.fetch_add(bytes, Ordering::Relaxed);
        for since in queued {
            self.sockets.written.add(since.elapsed());
        }
    }

    fn socket_queue_full(&self) {
        if self.enabled.load(Ordering::Relaxed) {
            self.sockets.queue_full.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Counts one listener poll and returns the window that it ended, if any.
    fn listener_polled(&self, polled: Duration, connections: usize, now_ms: u64) -> Option<Window> {
        self.listener.add(polled);
        let from = self.window_from.load(Ordering::Relaxed);
        let window_ms = u64::try_from(LOAD_WINDOW.as_millis()).unwrap_or(u64::MAX);
        if from != 0 && now_ms.saturating_sub(from) < window_ms {
            return None;
        }
        self.window_from
            .compare_exchange(from, now_ms.max(1), Ordering::Relaxed, Ordering::Relaxed)
            .ok()?;
        let window = Window {
            millis: now_ms.saturating_sub(from),
            connections: u64::try_from(connections).unwrap_or(u64::MAX),
            listener: self.listener.take(),
            sockets: self.sockets.take(),
            wait: self.wait.each_ref().map(Times::take),
            hold: self.hold.each_ref().map(Times::take),
        };
        // The first poll only starts the first window: what came before has no known length.
        (from != 0).then(|| {
            *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(window);
            window
        })
    }
}

fn started() -> Instant {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    *STARTED.get_or_init(Instant::now)
}

/// Starts to take the lock and listener times. The node calls it when `[metrics]` is configured.
pub fn measure_load() {
    started();
    LOAD.enabled.store(true, Ordering::Relaxed);
}

/// The time at which a frame is queued for its socket, while the load is measured.
pub(super) fn socket_frame_queued() -> Option<Instant> {
    LOAD.start()
}

/// Counts what a socket task read: `frames` ended in these `bytes`.
pub(super) fn socket_read(frames: u64, bytes: usize) {
    LOAD.socket_read(frames, bytes);
}

/// Counts one finished socket write of the frames `queued` at these times.
pub(super) fn socket_written(bytes: usize, queued: &[Instant]) {
    LOAD.socket_written(bytes, queued);
}

/// Counts a frame that has to wait for a place in the queue of its client.
pub(super) fn socket_queue_full() {
    LOAD.socket_queue_full();
}

/// The begin of a listener poll, while the load is measured.
pub(super) fn listener_poll_started() -> Option<Instant> {
    LOAD.start()
}

/// Counts a listener poll that began at `poll`, and reports the window that ended with it.
pub(super) fn listener_polled(poll: Option<Instant>, connections: usize) {
    let Some(poll) = poll else { return };
    let now_ms = u64::try_from(started().elapsed().as_millis()).unwrap_or(u64::MAX);
    if let Some(window) = LOAD.listener_polled(poll.elapsed(), connections, now_ms) {
        report(&window);
    }
}

fn report(window: &Window) {
    let mut figures = vec![
        ("listener_poll".to_owned(), window.listener),
        ("socket_written".to_owned(), window.sockets.written),
    ];
    for (index, user) in RuntimeUser::ALL.into_iter().enumerate() {
        let name = user.name();
        figures.push((format!("{name}_wait"), window.wait[index]));
        figures.push((format!("{name}_hold"), window.hold[index]));
    }
    let fields: Vec<(String, u64)> = figures
        .into_iter()
        .flat_map(|(name, figures)| {
            figures
                .values()
                .map(|(figure, value)| (format!("{name}_{figure}"), value))
        })
        .collect();
    let line = Line::new(Level::Info, "gameplay_transport", "runtime_load")
        .field("window_ms", FieldValue::U64(window.millis))
        .field("connections", FieldValue::U64(window.connections));
    let line = window
        .sockets
        .counts()
        .into_iter()
        .fold(line, |line, (name, value)| {
            line.field(name, FieldValue::U64(value))
        });
    let line = fields.iter().fold(line, |line, (name, value)| {
        line.field(name, FieldValue::U64(*value))
    });
    oteryn_error_codes::emit("oteryn-game-server", &line);
}

/// The figures of the last finished window for the metrics endpoint. Empty before the first one
/// and while nothing is measured.
#[must_use]
pub fn render_load() -> String {
    let last = *LOAD.last.lock().unwrap_or_else(PoisonError::into_inner);
    last.as_ref().map_or_else(String::new, exposition)
}

fn exposition(window: &Window) -> String {
    let mut body = String::new();
    let _ = writeln!(body, "runtime_load_window_ms {}", window.millis);
    for (figure, value) in window.listener.values() {
        let _ = writeln!(body, "listener_poll_{figure} {value}");
    }
    for (count, value) in window.sockets.counts() {
        let _ = writeln!(body, "{count} {value}");
    }
    for (figure, value) in window.sockets.written.values() {
        let _ = writeln!(body, "socket_written_{figure} {value}");
    }
    for (metric, users) in [
        ("runtime_lock_wait", &window.wait),
        ("runtime_lock_hold", &window.hold),
    ] {
        for (user, figures) in RuntimeUser::ALL.iter().zip(users) {
            for (figure, value) in figures.values() {
                let _ = writeln!(
                    body,
                    "{metric}_{figure}{{caller=\"{}\"}} {value}",
                    user.name()
                );
            }
        }
    }
    body
}

/// The wait of one caller for the Channel runtime lock, from here to [`Self::held`]. A caller
/// that gives the lock back to take a lower one first, and then tries again, is still waiting.
pub(super) struct RuntimeWait {
    load: &'static Load,
    user: RuntimeUser,
    since: Option<Instant>,
}

pub(super) fn wait_runtime(user: RuntimeUser) -> RuntimeWait {
    LOAD.wait_runtime(user)
}

impl RuntimeWait {
    /// The caller has the lock and keeps it only to know that it is free.
    pub(super) fn over(self) {
        if let Some(since) = self.since {
            self.load.wait[self.user as usize].add(since.elapsed());
        }
    }

    /// The caller has the lock and works under it. Its hold ends with the returned guard.
    pub(super) fn held<T: ?Sized>(self, guard: MutexGuard<'_, T>) -> RuntimeGuard<'_, T> {
        let (load, user) = (self.load, self.user);
        let since = self.since.map(|_| Instant::now());
        self.over();
        RuntimeGuard {
            guard,
            _hold: RuntimeHold { load, user, since },
        }
    }
}

/// A guard of the Channel runtime lock whose hold time is measured. The guard field drops
/// first, so taking the time never makes the hold longer.
pub(super) struct RuntimeGuard<'a, T: ?Sized> {
    guard: MutexGuard<'a, T>,
    _hold: RuntimeHold,
}

impl<T: ?Sized> Deref for RuntimeGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T: ?Sized> DerefMut for RuntimeGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

struct RuntimeHold {
    load: &'static Load,
    user: RuntimeUser,
    since: Option<Instant>,
}

impl Drop for RuntimeHold {
    fn drop(&mut self) {
        if let Some(since) = self.since {
            self.load.hold[self.user as usize].add(since.elapsed());
        }
    }
}

#[cfg(test)]
#[path = "node_metrics_tests.rs"]
mod tests;
