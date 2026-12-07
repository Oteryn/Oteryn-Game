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

#[derive(Serialize)]
pub(in crate::node) struct WorkerStatus {
    name: &'static str,
    started: bool,
    last_run_ms: Option<u64>,
    last_error: Option<JobError>,
    lag_ms: Option<u64>,
}

static WORKERS: Mutex<[Status; NAMES.len()]> = Mutex::new(
    [Status {
        last_run_ms: None,
        last_error: None,
        next_due: None,
        lag_ms: None,
        started: false,
    }; NAMES.len()],
);

fn workers() -> MutexGuard<'static, [Status; NAMES.len()]> {
    WORKERS.lock().unwrap_or_else(|error| error.into_inner())
}

pub(in crate::node) fn started(worker: Worker) {
    let mut rows = workers();
    rows[worker as usize].started = true;
    super::super::boot_report::loaded(
        super::super::boot_report::Step::Schedulers,
        rows.iter().filter(|row| row.started).count(),
    );
}

pub(in crate::node) fn begin(worker: Worker) {
    let mut rows = workers();
    let row = &mut rows[worker as usize];
    row.last_run_ms = Some(oteryn_error_codes::unix_ms());
    row.lag_ms = row.next_due.take().map(millis_late);
}

pub(in crate::node) fn complete(worker: Worker, delay: Option<Duration>, error: Option<u32>) {
    let mut rows = workers();
    let row = &mut rows[worker as usize];
    row.next_due = delay.map(|delay| Instant::now() + delay);
    if let Some(code) = error {
        row.last_error = Some(JobError {
            at_ms: oteryn_error_codes::unix_ms(),
            code,
        });
    }
}

pub(in crate::node) fn snapshot() -> Vec<WorkerStatus> {
    workers()
        .iter()
        .zip(NAMES)
        .map(|(row, name)| WorkerStatus {
            name,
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
