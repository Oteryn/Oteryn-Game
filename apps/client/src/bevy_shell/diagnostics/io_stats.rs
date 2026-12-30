use std::{collections::BTreeMap, io, sync::Mutex, time::Instant};
#[derive(Default)]
struct Count {
    ops: u64,
    bytes: u64,
    total: u64,
    max: u64,
    errors: u64,
}
static STATS: Mutex<BTreeMap<&str, Count>> = Mutex::new(BTreeMap::new());
pub(crate) fn timed(
    label: &'static str,
    op: impl FnOnce() -> io::Result<usize>,
) -> io::Result<usize> {
    let t = Instant::now();
    let r = op();
    let us = t.elapsed().as_micros() as u64;
    if let Ok(mut map) = STATS.lock() {
        let c = map.entry(label).or_default();
        c.ops += 1;
        c.bytes += r.as_ref().copied().unwrap_or_default() as u64;
        c.errors += u64::from(r.is_err());
        c.total += us;
        c.max = c.max.max(us);
    }
    r
}
pub(super) fn take() -> serde_json::Value {
    let mut value = serde_json::json!({});
    if let Ok(mut m) = STATS.lock() {
        for (name, c) in std::mem::take(&mut *m) {
            value[format!("{name}_ops")] = c.ops.into();
            value[format!("{name}_bytes")] = c.bytes.into();
            value[format!("{name}_max_us")] = c.max.into();
            value[format!("{name}_total_us")] = c.total.into();
            value[format!("{name}_errors")] = c.errors.into();
        }
    }
    value
}
