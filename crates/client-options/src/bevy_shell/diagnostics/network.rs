//! Game admission and in-game traffic only. Stream counts exclude TLS overhead.
//! TCP timings, where available, are the OS estimate, not command-response time.
use crate::traffic::monitor::latest;
use serde_json::{Value, json};
use std::{
    sync::{Mutex, atomic::Ordering::Relaxed},
    time::Instant,
};

#[derive(Clone, Copy)]
struct Snapshot {
    id: u64,
    time: Instant,
    rx: u64,
    tx: u64,
    rx_frames: u64,
    tx_frames: u64,
}
static LAST: Mutex<Option<Snapshot>> = Mutex::new(None);

pub(super) fn sample() -> Value {
    let Some(s) = latest() else {
        return json!({"active":false,"connection_id":null});
    };
    let now = Instant::now();
    let cur = Snapshot {
        id: s.id,
        time: now,
        rx: s.rx.bytes.load(Relaxed),
        tx: s.tx.bytes.load(Relaxed),
        rx_frames: s.rx.frames.load(Relaxed),
        tx_frames: s.tx.frames.load(Relaxed),
    };
    let prev = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(cur)
        .filter(|p| p.id == cur.id)
        .unwrap_or(Snapshot {
            id: s.id,
            time: s.start,
            rx: 0,
            tx: 0,
            rx_frames: 0,
            tx_frames: 0,
        });
    let seconds = now.saturating_duration_since(prev.time).as_secs_f64();
    let rate =
        |a: u64, b: u64| (seconds > 0.).then(|| (a.saturating_sub(b) as f64 / seconds).round());
    let elapsed = now.saturating_duration_since(s.start).as_micros() as u64;
    let age = |bytes: u64, t: u64| (bytes != 0).then(|| elapsed.saturating_sub(t) / 1000);
    let mut report = json!({
        "active":s.active.load(Relaxed),
        "connection_id":cur.id,
        "interval_ms":(seconds*1000.).round(),
        "rx_bytes":cur.rx,"tx_bytes":cur.tx,
        "rx_Bps":rate(cur.rx,prev.rx),"tx_Bps":rate(cur.tx,prev.tx),
        "rx_frames":cur.rx_frames,"tx_frames":cur.tx_frames,
        "rx_frames_s":rate(cur.rx_frames,prev.rx_frames),
        "tx_frames_s":rate(cur.tx_frames,prev.tx_frames),
        "largest_rx_body_bytes":s.rx.largest_body.load(Relaxed),
        "largest_tx_body_bytes":s.tx.largest_body.load(Relaxed),
        "last_rx_age_ms":age(cur.rx,s.rx.last_io_us.load(Relaxed)),
        "last_tx_age_ms":age(cur.tx,s.tx.last_io_us.load(Relaxed)),
        "rx_errors":s.rx.errors.load(Relaxed),
        "tx_errors":s.tx.errors.load(Relaxed),
        "tcp_rtt_us":null,"tcp_jitter_us":null,
        "tcp_retransmitted_bytes":null,"tcp_sample_age_ms":null,
    });
    let history = s
        .tcp
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, tcp)) = history.last {
        let n = history.differences.len();
        let delta = history
            .differences
            .iter()
            .map(|d| u64::from(*d))
            .sum::<u64>();
        report["tcp_sample_age_ms"] = json!(now.saturating_duration_since(at).as_millis() as u64);
        report["tcp_rtt_us"] = json!(tcp.rtt_us);
        report["tcp_min_rtt_us"] = json!(tcp.min_rtt_us);
        report["tcp_jitter_us"] = json!(delta.checked_div(n as u64));
        report["tcp_jitter_differences"] = json!(n);
        report["tcp_retransmitted_bytes"] = json!(tcp.retrans_bytes);
        report["tcp_bytes_in_flight"] = json!(tcp.inflight);
        report["tcp_reordered_bytes"] = json!(tcp.reordered);
        report["tcp_rx_bytes"] = json!(tcp.in_bytes);
        report["tcp_tx_bytes"] = json!(tcp.out_bytes);
        report["tcp_timeouts"] = json!(tcp.timeouts);
        report["tcp_duplicate_acks"] = json!(tcp.dup_ack);
    }
    report
}
