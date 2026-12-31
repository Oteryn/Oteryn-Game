//! Timing of the node's Channels: completed source-owner ticks, the wait and hold time
//! of the Channel runtime lock by a fixed set of callers, whole polls of the gameplay
//! listener, and the frames of its socket tasks.
//!
//! The lock, listener and socket figures are taken only while the `[metrics]` endpoint is
//! configured. Otherwise a measured place costs one relaxed load. They are counted in atomics,
//! without a lock, over a window of about ten seconds; the end of a window writes one
//! `runtime_load` line and publishes its figures to the endpoint.

use crate::foundation::ChannelId;
use oteryn_error_codes::{
    FieldValue, Level, Line,
    metrics::{Histogram, Registry},
};
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::node_metrics::{
    BUCKETS, Figures, Load, Times, Traffic, bucket_floor, bucket_of,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::node_metrics::{LOAD, Window};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::node_metrics::{
    RuntimeUser, wait_runtime,
};
use std::fmt::Write as _;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The latest tick of each Channel of this process, of which there are a few at most.
static LAST_TICKS: Mutex<Vec<(ChannelId, Duration)>> = Mutex::new(Vec::new());

/// Elapsed time of the latest completed source-owner tick of `channel`.
#[must_use]
pub fn last_channel_tick_time(channel: ChannelId) -> Option<Duration> {
    LAST_TICKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find_map(|(known, elapsed)| (*known == channel).then_some(*elapsed))
}

pub(super) fn record_channel_tick(channel: ChannelId, elapsed: Duration) {
    static TICKS: OnceLock<Arc<Histogram>> = OnceLock::new();
    let histogram =
        TICKS.get_or_init(|| Registry::global().histogram("channel_source_tick_ms", &[]));
    histogram.observe(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
    let mut ticks = LAST_TICKS.lock().unwrap_or_else(PoisonError::into_inner);
    match ticks.iter_mut().find(|(known, _)| *known == channel) {
        Some((_, last)) => *last = elapsed,
        None => ticks.push((channel, elapsed)),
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

#[cfg(test)]
#[path = "node_metrics_tests.rs"]
mod tests;
