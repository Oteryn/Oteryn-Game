//! Bounded local worker status for the node diagnostics read.

use serde::Serialize;
use std::{
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub(in crate::node) enum Worker {
    Coin,
    Enforcement,
    Guild,
    HouseRent,
    Journal,
    Market,
    Raid,
    WorldChanges,
}

const NAMES: [&str; 8] = [
    "coin",
    "enforcement",
    "guild",
    "house_rent",
    "journal",
    "market",
    "raid",
    "world_changes",
];

#[derive(Clone, Copy, Serialize)]
struct JobError {
    at_ms: u64,
    code: u32,
}

#[derive(Clone, Copy)]
struct Status {
    last_run_ms: Option<u64>,
    last_error: Option<JobError>,
    next_due: Option<Instant>,
    lag_ms: Option<u64>,
    started: bool,
}

const IDLE: Status = Status {
    last_run_ms: None,
    last_error: None,
    next_due: None,
    lag_ms: None,
    started: false,
};

/// The status of a worker that each of several Channels runs for itself.
struct ChannelRow {
    worker: Worker,
    channel: String,
    status: Status,
}

struct Workers {
    node: [Status; NAMES.len()],
    channels: Vec<ChannelRow>,
}

impl Workers {
    fn row(&mut self, worker: Worker, channel: Option<&str>) -> &mut Status {
        let Some(channel) = channel else {
            return &mut self.node[worker as usize];
        };
        let index = self
            .channels
            .iter()
            .position(|row| row.worker as usize == worker as usize && row.channel == channel)
            .unwrap_or_else(|| {
                self.channels.push(ChannelRow {
                    worker,
                    channel: channel.to_owned(),
                    status: IDLE,
                });
                self.channels.len() - 1
            });
        &mut self.channels[index].status
    }
}

#[derive(Serialize)]
pub(in crate::node) struct WorkerStatus {
    name: &'static str,
    /// Only for a worker that each of several Channels runs for itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<String>,
    started: bool,
    last_run_ms: Option<u64>,
    last_error: Option<JobError>,
    lag_ms: Option<u64>,
}

static WORKERS: Mutex<Workers> = Mutex::new(Workers {
    node: [IDLE; NAMES.len()],
    channels: Vec::new(),
});

fn workers() -> MutexGuard<'static, Workers> {
    WORKERS.lock().unwrap_or_else(|error| error.into_inner())
}

pub(in crate::node) fn started(worker: Worker) {
    started_in(worker, None);
}

/// `channel` is given only when several Channels run this worker.
pub(in crate::node) fn started_in(worker: Worker, channel: Option<&str>) {
    let mut rows = workers();
    rows.row(worker, channel).started = true;
    let channels = rows.channels.iter().map(|row| &row.status);
    super::super::boot_report::loaded(
        super::super::boot_report::Step::Schedulers,
        rows.node
            .iter()
            .chain(channels)
            .filter(|row| row.started)
            .count(),
    );
}

pub(in crate::node) fn begin(worker: Worker, channel: Option<&str>) {
    let mut rows = workers();
    let row = rows.row(worker, channel);
    row.last_run_ms = Some(oteryn_error_codes::unix_ms());
    row.lag_ms = row.next_due.take().map(millis_late);
}

pub(in crate::node) fn complete(
    worker: Worker,
    channel: Option<&str>,
    delay: Option<Duration>,
    error: Option<u32>,
) {
    let mut rows = workers();
    let row = rows.row(worker, channel);
    row.next_due = delay.map(|delay| Instant::now() + delay);
    if let Some(code) = error {
        row.last_error = Some(JobError {
            at_ms: oteryn_error_codes::unix_ms(),
            code,
        });
    }
}

pub(in crate::node) fn snapshot() -> Vec<WorkerStatus> {
    statuses(&workers())
}

/// One row for each worker, or one for each Channel where several run it.
fn statuses(workers: &Workers) -> Vec<WorkerStatus> {
    let per_channel = |worker: usize| {
        workers
            .channels
            .iter()
            .filter(move |row| row.worker as usize == worker)
    };
    workers
        .node
        .iter()
        .enumerate()
        .filter(|(worker, _)| per_channel(*worker).next().is_none())
        .map(|(worker, status)| (worker, None, status))
        .chain(workers.channels.iter().map(|row| {
            let channel = Some(row.channel.clone());
            (row.worker as usize, channel, &row.status)
        }))
        .map(|(worker, channel_id, row)| WorkerStatus {
            name: NAMES[worker],
            channel_id,
            started: row.started,
            last_run_ms: row.last_run_ms,
            last_error: row.last_error,
            lag_ms: row.lag_ms.max(row.next_due.map(millis_late)),
        })
        .collect()
}

fn millis_late(expected: Instant) -> u64 {
    u64::try_from(expected.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_of_several_channels_has_a_row_for_each() -> serde_json::Result<()> {
        let mut workers = Workers {
            node: [IDLE; NAMES.len()],
            channels: Vec::new(),
        };
        workers.row(Worker::Raid, None).started = true;
        let one = serde_json::to_value(statuses(&workers))?;
        let names: Vec<_> = one.as_array().into_iter().flatten().collect();
        assert_eq!(names.len(), NAMES.len());
        assert!(names.iter().all(|row| row.get("channel_id").is_none()));

        workers.row(Worker::Raid, Some("first")).started = true;
        workers.row(Worker::Raid, Some("second")).last_run_ms = Some(7);
        workers.row(Worker::Raid, Some("second")).started = true;
        let several = serde_json::to_value(statuses(&workers))?;
        let raids: Vec<_> = several
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["name"] == "raid")
            .map(|row| (row["channel_id"].as_str(), row["last_run_ms"].as_u64()))
            .collect();
        assert_eq!(raids, [(Some("first"), None), (Some("second"), Some(7))]);
        Ok(())
    }
}
