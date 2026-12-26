//! Timing of the node's primary Channel: completed source-owner ticks, the wait and hold time
//! of the Channel runtime lock by a fixed set of callers, whole polls of the gameplay
//! listener, and the frames of its socket tasks.
//!
//! The lock, listener and socket figures are taken only while the `[metrics]` endpoint is
//! configured. Otherwise a measured place costs one relaxed load. They are counted in atomics,
//! without a lock, over a window of about ten seconds; the end of a window writes one
//! `runtime_load` line and publishes its figures to the endpoint.

use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::MutexGuard;

/// How long one window of the lock and listener times lasts at least.
pub const LOAD_WINDOW: Duration = Duration::from_secs(10);

pub static LOAD: Load = Load::new();

/// The callers of the Channel runtime lock that are measured by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeUser {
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
    pub const ALL: [Self; 7] = [
        Self::Monsters,
        Self::Attack,
        Self::Combat,
        Self::Spells,
        Self::View,
        Self::Step,
        Self::Conditions,
    ];

    pub const fn name(self) -> &'static str {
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
pub const PARTS_BITS: u32 = 3;

pub const PARTS: usize = 1 << PARTS_BITS;

/// The last bucket starts above one hour in microseconds.
pub const BUCKETS: usize = 32 * PARTS;

pub fn bucket_of(micros: u64) -> usize {
    let bits = u64::BITS - micros.leading_zeros();
    let cut = bits.saturating_sub(PARTS_BITS + 1);
    // Below 16 the value is its own bucket; above it each power of two has eight.
    let index = u64::from(cut) * PARTS as u64 + (micros >> cut);
    usize::try_from(index).map_or(BUCKETS - 1, |index| index.min(BUCKETS - 1))
}

/// The smallest time of a bucket, in microseconds.
pub fn bucket_floor(index: usize) -> u64 {
    let cut = (index / PARTS).saturating_sub(1);
    let kept = index - cut * PARTS;
    (kept as u64) << cut
}

/// The times of one window, counted without a lock.
pub struct Times {
    pub counts: [AtomicU64; BUCKETS],
    pub total_us: AtomicU64,
    pub max_us: AtomicU64,
}

impl Times {
    pub const fn new() -> Self {
        Self {
            counts: [const { AtomicU64::new(0) }; BUCKETS],
            total_us: AtomicU64::new(0),
            max_us: AtomicU64::new(0),
        }
    }

    pub fn add(&self, time: Duration) {
        let micros = u64::try_from(time.as_micros()).unwrap_or(u64::MAX);
        if let Some(count) = self.counts.get(bucket_of(micros)) {
            count.fetch_add(1, Ordering::Relaxed);
        }
        self.total_us.fetch_add(micros, Ordering::Relaxed);
        self.max_us.fetch_max(micros, Ordering::Relaxed);
    }

    /// The figures since the last call, which starts the next window.
    pub fn take(&self) -> Figures {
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
pub struct Figures {
    pub count: u64,
    pub p50_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
    pub total_us: u64,
}

impl Figures {
    pub fn values(self) -> [(&'static str, u64); 5] {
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
pub struct Window {
    pub millis: u64,
    pub connections: u64,
    pub listener: Figures,
    pub sockets: Traffic,
    pub wait: [Figures; RuntimeUser::ALL.len()],
    pub hold: [Figures; RuntimeUser::ALL.len()],
}

/// What all socket tasks moved in one window.
pub struct Sockets {
    pub frames_in: AtomicU64,
    pub bytes_in: AtomicU64,
    pub bytes_out: AtomicU64,
    /// Frames that found the queue of their client full and waited.
    pub queue_full: AtomicU64,
    /// From queueing a frame to the end of its socket write, once for each frame.
    pub written: Times,
}

impl Sockets {
    pub const fn new() -> Self {
        Self {
            frames_in: AtomicU64::new(0),
            bytes_in: AtomicU64::new(0),
            bytes_out: AtomicU64::new(0),
            queue_full: AtomicU64::new(0),
            written: Times::new(),
        }
    }

    pub fn take(&self) -> Traffic {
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
pub struct Traffic {
    pub frames_in: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub queue_full: u64,
    pub written: Figures,
}

impl Traffic {
    pub fn counts(self) -> [(&'static str, u64); 4] {
        [
            ("socket_frames_in", self.frames_in),
            ("socket_bytes_in", self.bytes_in),
            ("socket_bytes_out", self.bytes_out),
            ("socket_queue_full", self.queue_full),
        ]
    }
}

pub struct Load {
    pub enabled: AtomicBool,
    /// Milliseconds from [`started`] to the begin of the window; zero before the first one.
    pub window_from: AtomicU64,
    pub listener: Times,
    pub sockets: Sockets,
    pub wait: [Times; RuntimeUser::ALL.len()],
    pub hold: [Times; RuntimeUser::ALL.len()],
    /// Written once in a window and read by a scrape, never on a measured path.
    pub last: Mutex<Option<Window>>,
}

impl Load {
    pub const fn new() -> Self {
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

    pub fn start(&self) -> Option<Instant> {
        self.enabled.load(Ordering::Relaxed).then(Instant::now)
    }

    pub fn wait_runtime(&'static self, user: RuntimeUser) -> RuntimeWait {
        RuntimeWait {
            load: self,
            user,
            since: self.start(),
        }
    }

    pub fn socket_read(&self, frames: u64, bytes: usize) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        self.sockets.frames_in.fetch_add(frames, Ordering::Relaxed);
        self.sockets.bytes_in.fetch_add(bytes, Ordering::Relaxed);
    }

    /// `queued` has no entry for a frame that was queued while nothing was measured.
    pub fn socket_written(&self, bytes: usize, queued: &[Instant]) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        self.sockets.bytes_out.fetch_add(bytes, Ordering::Relaxed);
        for since in queued {
            self.sockets.written.add(since.elapsed());
        }
    }

    pub fn socket_queue_full(&self) {
        if self.enabled.load(Ordering::Relaxed) {
            self.sockets.queue_full.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Counts one listener poll and returns the window that it ended, if any.
    pub fn listener_polled(
        &self,
        polled: Duration,
        connections: usize,
        now_ms: u64,
    ) -> Option<Window> {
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

/// The wait of one caller for the Channel runtime lock, from here to [`Self::held`]. A caller
/// that gives the lock back to take a lower one first, and then tries again, is still waiting.
pub struct RuntimeWait {
    pub load: &'static Load,
    pub user: RuntimeUser,
    pub since: Option<Instant>,
}

pub fn wait_runtime(user: RuntimeUser) -> RuntimeWait {
    LOAD.wait_runtime(user)
}

impl RuntimeWait {
    /// The caller has the lock and keeps it only to know that it is free.
    pub fn over(self) {
        if let Some(since) = self.since {
            self.load.wait[self.user as usize].add(since.elapsed());
        }
    }

    /// The caller has the lock and works under it. Its hold ends with the returned guard.
    pub fn held<T: ?Sized>(self, guard: MutexGuard<'_, T>) -> RuntimeGuard<'_, T> {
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
pub struct RuntimeGuard<'a, T: ?Sized> {
    pub guard: MutexGuard<'a, T>,
    pub _hold: RuntimeHold,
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

pub struct RuntimeHold {
    pub load: &'static Load,
    pub user: RuntimeUser,
    pub since: Option<Instant>,
}

impl Drop for RuntimeHold {
    fn drop(&mut self) {
        if let Some(since) = self.since {
            self.load.hold[self.user as usize].add(since.elapsed());
        }
    }
}
