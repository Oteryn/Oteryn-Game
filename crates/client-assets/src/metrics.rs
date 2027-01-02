//! Bounded interval counters, never store filenames or file contents.
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};
#[derive(Default)]
struct Cost {
    count: u64,
    bytes: u64,
    sum: u64,
    max: u64,
    failed: u64,
    hist: [u64; 32],
}
static STATS: Mutex<BTreeMap<&str, Cost>> = Mutex::new(BTreeMap::new());
pub(crate) static HITS: AtomicU64 = AtomicU64::new(0);
pub(crate) fn timed<T, E>(
    name: &'static str,
    op: impl FnOnce() -> Result<T, E>,
    size: impl FnOnce(&T) -> usize,
) -> Result<T, E> {
    let start = Instant::now();
    let result = op();
    let us = start.elapsed().as_micros() as u64;
    let bytes = result.as_ref().map(size).unwrap_or_default();
    if let Ok(mut map) = STATS.lock() {
        let c = map.entry(name).or_default();
        c.count += 1;
        c.bytes += bytes as u64;
        c.sum += us;
        c.max = c.max.max(us);
        c.failed += u64::from(result.is_err());
        c.hist[(64 - us.saturating_sub(1).leading_zeros() as usize).min(31)] += 1;
    }
    result
}
pub fn drain() -> Value {
    let mut v = json!({"sheet_hits":HITS.swap(0,Relaxed)});
    if let Ok(mut map) = STATS.lock() {
        for (name, c) in std::mem::take(&mut *map) {
            let mut total = 0;
            let mut limit = 0;
            for (i, n) in c.hist.iter().enumerate() {
                total += n;
                if total * 100 >= 95 * c.count {
                    limit = 1_u64 << i;
                    break;
                }
            }
            v[name] = json!({"calls":c.count,"bytes":c.bytes,"total_us":c.sum,"max_us":c.max,"p95_bucket_us":limit,"failed":c.failed});
        }
    }
    v
}
