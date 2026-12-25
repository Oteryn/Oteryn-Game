//! Compose node-owned metrics from the Channel runtime and holder state.
//!
//! Enable the endpoint with the following node configuration.
//!
//! ```toml
//! [metrics]
//! address = "127.0.0.1:9400"
//! ```
//!
//! Point the agent source at `http://127.0.0.1:9400/metrics` and allowlist
//! `tick_time_ms`, `players_online`, `pg_pool_wait_ms`, `queue_depth`, and
//! `error_rate_per_second`. Tick time is the last completed primary Channel
//! source-owner turn. Players are committed sessions in that Channel runtime,
//! including reconnect grace. Pool wait is the oldest active checkout wait.
//! The aggregate queue depth counts the holder and Platform enforcement queues.
//! Error rate averages over the last ten one-second buckets.
//!
//! The endpoint also turns on the measurement of the Channel runtime lock and of the gameplay
//! listener. `runtime_lock_wait_*` and `runtime_lock_hold_*` (by `caller`) and `listener_poll_*`
//! are the count, the p50, p99 and highest time and the sum of all times, in microseconds, of
//! the last finished window of about ten seconds; `runtime_load_window_ms` is its length. The
//! node writes the same figures in one `runtime_load` line at the end of each window. `socket_*`
//! counts the frames, bytes, full queues and write times of the socket tasks in that window.

use super::metrics_http::{self, Snapshot};
use crate::{
    durability::DurabilityRoot,
    foundation::{ChannelId, ChannelRuntimeV1, WorldId},
};
use oteryn_error_codes::{
    Level, Line,
    metrics::{Counter, Registry},
};
use serde::Deserialize;
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};
use tokio::{net::TcpListener, sync::oneshot, task::JoinHandle};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricsConfig {
    /// HTTP address for the same-host agent, IPv4 or IPv6 loopback only.
    pub address: SocketAddr,
}

pub(super) struct ExporterTask {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl ExporterTask {
    pub(super) fn start(
        listener: TcpListener,
        root: DurabilityRoot,
        runtime: Arc<tokio::sync::Mutex<ChannelRuntimeV1>>,
        (world, channel): (WorldId, ChannelId),
        enforcement_queue: impl Fn() -> usize + Send + 'static,
    ) -> Self {
        crate::gameplay_transport::node_metrics::measure_load();
        let (stop, stopped) = oneshot::channel();
        let task = oteryn_task_supervisor::spawn_lifecycle_supervised(
            "node.metrics_exporter",
            None,
            async move {
                let world_id = super::uuid_text(world.as_bytes());
                let channel_id = super::uuid_text(channel.as_bytes());
                let render = move || {
                    let players_online = runtime
                        .try_lock()
                        .ok()
                        .and_then(|runtime| runtime.current_player_session_count().ok());
                    let mut body = Snapshot {
                        world_id: &world_id,
                        channel_id: &channel_id,
                        tick_time: crate::gameplay_transport::node_metrics::last_channel_tick_time(
                        ),
                        players_online,
                        pg: root.holder_pool_metrics(),
                        enforcement_queue: enforcement_queue(),
                        error_rate: error_rate(),
                    }
                    .render(Registry::global());
                    body.push_str(&crate::gameplay_transport::node_metrics::render_load());
                    body
                };
                if let Err(error) = metrics_http::serve(listener, render, async {
                    let _ = stopped.await;
                })
                .await
                {
                    super::serve::event(&format!(
                        "event=metrics_exporter state=stopped reason={:?}",
                        error.kind()
                    ));
                }
            },
        );
        Self { stop, task }
    }

    pub(super) async fn stop(self) {
        let _ = self.stop.send(());
        let _ = self.task.await;
    }
}

const RATE_SECONDS: usize = 10;
type ErrorBuckets = [(u64, u64); RATE_SECONDS];
static ERROR_BUCKETS: Mutex<ErrorBuckets> = Mutex::new([(0, 0); RATE_SECONDS]);

fn elapsed_second() -> u64 {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    STARTED.get_or_init(Instant::now).elapsed().as_secs()
}

/// Called from the existing process error sink before log filtering.
pub(super) fn record_error(line: &Line<'_>) {
    if line.code.is_none() && line.level != Level::Error {
        return;
    }
    static TOTAL: OnceLock<Arc<Counter>> = OnceLock::new();
    let registry = Registry::global();
    TOTAL
        .get_or_init(|| registry.counter("node_errors_total", &[]))
        .increment();
    if let Some(code) = line.code {
        registry
            .counter("node_errors_total", &[("code", code.name)])
            .increment();
    }

    if let Ok(mut buckets) = ERROR_BUCKETS.lock() {
        let now = elapsed_second();
        let (second, count) = &mut buckets[(now % RATE_SECONDS as u64) as usize];
        if *second != now {
            *second = now;
            *count = 0;
        }
        *count = count.saturating_add(1);
    }
}

fn error_rate() -> f64 {
    let buckets = ERROR_BUCKETS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = elapsed_second();
    buckets
        .iter()
        .filter(|(second, _)| now - *second < RATE_SECONDS as u64)
        .map(|(_, count)| *count as f64)
        .sum::<f64>()
        / RATE_SECONDS as f64
}
