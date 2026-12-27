//! Opt-in inclusive timings of Bevy system spans. Parallel spans can overlap.
//! System names only. No event payloads, entity values or account data.
use bevy::log::tracing_subscriber::{Layer, Registry, layer::Context};
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};
use tracing::{
    field::{Field, Visit},
    span::{Attributes, Id},
};

pub(super) struct Timings;

#[derive(Default)]
struct Cost {
    name: String,
    kind: &'static str,
    calls: AtomicU64,
    nanos: AtomicU64,
    worst: AtomicU64,
}
impl Visit for Cost {
    fn record_debug(&mut self, f: &Field, v: &dyn std::fmt::Debug) {
        if f.name() == "name" {
            self.name = format!("{v:?}");
        }
    }
    fn record_str(&mut self, f: &Field, v: &str) {
        if f.name() == "name" {
            self.name = v.to_owned();
        }
    }
}
static COSTS: Mutex<Vec<Arc<Cost>>> = Mutex::new(Vec::new());
static INDEX: std::sync::LazyLock<
    Mutex<std::collections::HashMap<(&'static str, String), Arc<Cost>>>,
> = std::sync::LazyLock::new(Default::default);
static FRAME: AtomicU64 = AtomicU64::new(0);
thread_local! {static ACTIVE:RefCell<Vec<(Id,Arc<Cost>,Instant)>>=const{RefCell::new(Vec::new())};}
impl Layer<Registry> for Timings {
    fn on_new_span(&self, a: &Attributes<'_>, id: &Id, c: Context<'_, Registry>) {
        let kind = a.metadata().name();
        if !matches!(kind, "system" | "system_commands") {
            return;
        }
        let Some(span) = c.span(id) else {
            return;
        };
        let mut cost = Cost {
            kind,
            ..Default::default()
        };
        a.record(&mut cost);
        let Ok(mut index) = INDEX.lock() else { return };
        let key = (kind, cost.name.clone());
        if index.len() >= 50000 && !index.contains_key(&key) {
            return;
        }
        let entry = index.entry(key).or_insert_with(|| {
            let item = Arc::new(cost);
            if let Ok(mut all) = COSTS.lock() {
                all.push(item.clone());
            }
            item
        });
        span.extensions_mut().insert(entry.clone());
    }
    fn on_enter(&self, id: &Id, c: Context<'_, Registry>) {
        if !(31..=270).contains(&FRAME.load(Relaxed)) {
            return;
        }
        if let Some(span) = c.span(id)
            && let Some(cost) = span.extensions().get::<Arc<Cost>>()
        {
            ACTIVE.with(|a| {
                a.borrow_mut()
                    .push((id.clone(), cost.clone(), Instant::now()))
            });
        }
    }
    fn on_exit(&self, id: &Id, _: Context<'_, Registry>) {
        // Keep draining open spans at the end of a capture, but skip TLS
        // access before the first capture.
        if FRAME.load(Relaxed) == 0 && !MANUAL.load(Relaxed) {
            return;
        }
        ACTIVE.with(|a| {
            let mut active = a.borrow_mut();
            if active.last().is_some_and(|x| &x.0 == id)
                && let Some((_, cost, t)) = active.pop()
            {
                let n = t.elapsed().as_nanos() as u64;
                cost.calls.fetch_add(1, Relaxed);
                cost.nanos.fetch_add(n, Relaxed);
                cost.worst.fetch_max(n, Relaxed);
            }
        });
    }
}
static MANUAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RESULT: Mutex<Option<String>> = Mutex::new(None);
pub(super) fn take() -> Option<String> {
    RESULT.lock().ok()?.take()
}
pub(super) fn request() {
    if let Ok(all) = COSTS.lock() {
        for c in all.iter() {
            c.calls.store(0, Relaxed);
            c.nanos.store(0, Relaxed);
            c.worst.store(0, Relaxed);
        }
    }
    FRAME.store(0, Relaxed);
    MANUAL.store(true, Relaxed);
}
pub(super) fn advance(focus: bool, game: bool) {
    static AUTO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let manual = MANUAL.load(Relaxed);
    if !manual && !*AUTO.get_or_init(|| std::env::var("OTERYN_FRAME_PROFILE").as_deref() == Ok("1"))
    {
        return;
    }
    let playing = focus && (manual || game);
    if FRAME.load(Relaxed) > 270 {
        return;
    }
    if !playing {
        if FRAME.swap(0, Relaxed) > 30
            && let Ok(all) = COSTS.lock()
        {
            for c in all.iter() {
                c.calls.store(0, Relaxed);
                c.nanos.store(0, Relaxed);
                c.worst.store(0, Relaxed);
            }
        }
        return;
    }
    if FRAME.fetch_add(1, Relaxed) != 270 {
        return;
    }
    let Ok(all) = COSTS.lock() else {
        return;
    };
    let mut rows = all
        .iter()
        .enumerate()
        .map(|(i, c)| (c.nanos.load(Relaxed), i, c))
        .collect::<Vec<_>>();
    rows.sort_unstable_by_key(|r| std::cmp::Reverse(r.0));
    let mut csv = String::from("index,kind,calls,us_per_frame,max_us,system\n");
    for (n, i, c) in rows {
        if manual && c.calls.load(Relaxed) == 0 {
            continue;
        }
        csv.push_str(&format!(
            "{i},{},{},{:.3},{:.3},\"{}\"\n",
            c.kind,
            c.calls.load(Relaxed),
            n as f64 / 240000.,
            c.worst.load(Relaxed) as f64 / 1000.,
            c.name.replace('"', "\"\"")
        ));
    }
    if manual {
        if let Ok(mut r) = RESULT.lock() {
            *r = Some(csv);
        }
        MANUAL.store(false, Relaxed);
        return;
    }
    if let Some(path) = crate::play::PreferenceStore::path() {
        if let Err(e) = std::fs::write(path.with_extension("system-profile.csv"), csv) {
            eprintln!("system profile write failed: {e}");
        }
    }
}
