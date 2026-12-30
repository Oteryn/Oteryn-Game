use serde_json::{Value, json};
use std::{sync::Mutex, time::Instant};

struct Exchange {
    start: Instant,
    before: Instant,
    done: Instant,
    cap: u64,
    kind: u64,
    status: &'static str,
}
static EXCHANGES: Mutex<Vec<Exchange>> = Mutex::new(Vec::new());
pub(crate) fn exchange(start: Instant, before: Instant, cap: u64, kind: u64, status: &'static str) {
    let done = Instant::now();
    if let Ok(mut q) = EXCHANGES.lock()
        && q.len() < 4096
    {
        q.push(Exchange {
            start,
            before,
            done,
            cap,
            kind,
            status,
        });
    }
}
/// The commands since the last call, with their start counted from `origin`.
pub(crate) fn take_exchanges(origin: Instant) -> Vec<Value> {
    let Ok(mut q) = EXCHANGES.lock() else {
        return Vec::new();
    };
    q.drain(..)
        .map(|e| {
            json!({"start_us":e.start.saturating_duration_since(origin).as_micros() as u64,"preflight_us":e.before.duration_since(e.start).as_micros() as u64,"exchange_us":e.done.duration_since(e.before).as_micros() as u64,"capability":e.cap,"kind":e.kind,"status":e.status})
        })
        .collect()
}
