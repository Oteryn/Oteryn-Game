//! Process-wide Rust heap counters. Native driver allocations are reported separately by Windows.
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::{Duration, Instant},
};
#[repr(align(64))]
struct Slot {
    allocated: AtomicU64,
    released: AtomicU64,
    allocs: AtomicU64,
    frees: AtomicU64,
    large: AtomicU64,
}
static SLOTS: [Slot; 128] = [const {
    Slot {
        allocated: AtomicU64::new(0),
        released: AtomicU64::new(0),
        allocs: AtomicU64::new(0),
        frees: AtomicU64::new(0),
        large: AtomicU64::new(0),
    }
}; 128];
// Assign a cache line per worker. Hashing addresses made large aligned
// allocations contend on slot zero. Const TLS has no allocator or destructor.
thread_local! {
    static WORKER: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn account(p: *mut u8, n: usize, add: bool) {
    if p.is_null() {
        return;
    }
    let index = WORKER
        .try_with(|worker| {
            worker.get().unwrap_or_else(|| {
                let i = NEXT.fetch_add(1, Relaxed) % SLOTS.len();
                worker.set(Some(i));
                i
            })
        })
        .unwrap_or(0);
    let c = &SLOTS[index];
    if add {
        c.allocated.fetch_add(n as u64, Relaxed);
        c.allocs.fetch_add(1, Relaxed);
        if n >= 1048576 {
            c.large.fetch_add(1, Relaxed);
        }
    } else {
        c.released.fetch_add(n as u64, Relaxed);
        c.frees.fetch_add(1, Relaxed);
    }
}
struct Heap;
#[global_allocator]
static HEAP: Heap = Heap;
// SAFETY: all pointer and layout arguments pass through unchanged to System.
// Counter updates do not allocate, lock, unwind, or dereference the pointer.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // SAFETY: caller provides a valid allocation layout.
        let p = unsafe { System.alloc(l) };
        account(p, l.size(), true);
        p
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        // SAFETY: same layout, preserving zero initialization.
        let p = unsafe { System.alloc_zeroed(l) };
        account(p, l.size(), true);
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        account(p, l.size(), false);
        // SAFETY: original allocation and matching layout from caller.
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        // SAFETY: caller supplies matching old layout and a valid new size.
        let q = unsafe { System.realloc(p, l, n) };
        if !q.is_null() {
            account(p, l.size(), false);
            account(q, n, true);
        }
        q
    }
}
#[derive(Default)]
pub(super) struct History {
    prev: [u64; 5],
    points: VecDeque<(Instant, u64)>,
    phase: String,
}
impl History {
    pub(super) fn sample(&mut self, phase: &str) -> Value {
        let mut a = [0u64; 5];
        for s in &SLOTS {
            for (d, v) in
                a.iter_mut()
                    .zip([&s.allocated, &s.released, &s.allocs, &s.frees, &s.large])
            {
                *d += v.load(Relaxed);
            }
        }
        let live = a[0].saturating_sub(a[1]);
        let now = Instant::now();
        if self.phase != phase {
            self.points.clear();
            self.phase = phase.into();
        }
        self.points.push_back((now, live));
        while self
            .points
            .front()
            .is_some_and(|p| p.0.elapsed() > Duration::from_secs(300))
        {
            self.points.pop_front();
        }
        let delta = |i: usize| a[i].saturating_sub(self.prev[i]);
        let floor = |start, end| {
            self.points
                .iter()
                .filter(|(t, _)| (start..end).contains(&t.elapsed().as_secs()))
                .map(|(_, b)| *b)
                .min()
        };
        let growth = floor(0, 30)
            .zip(floor(60, 90))
            .map(|(x, y)| x as i64 - y as i64);
        let v = json!({"rust_live_bytes":live,"live_blocks":a[2].saturating_sub(a[3]),"allocated_bytes":delta(0),"freed_bytes":delta(1),"allocations":delta(2),"frees":delta(3),"allocations_1MiB":delta(4),"floor_growth_60s_bytes":growth,"retention_warning":growth.map(|n|n>16*1024*1024),"window_s":self.points.front().map(|p|p.0.elapsed().as_secs())});
        self.prev = a;
        v
    }
}
static BEAT: AtomicU64 = AtomicU64::new(0);
static FRAME: AtomicU64 = AtomicU64::new(0);
static STALLS: AtomicU64 = AtomicU64::new(0);
static ORIGIN: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
pub(super) fn heartbeat(frame: u64) {
    FRAME.store(frame, Relaxed);
    BEAT.store(ORIGIN.elapsed().as_millis() as u64, Relaxed);
}
pub(super) fn stalls() -> u64 {
    STALLS.load(Relaxed)
}
#[derive(bevy::prelude::Resource)]
pub(super) struct Watch(pub std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}
impl Watch {
    pub(super) fn start() -> Self {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let quit = stop.clone();
        let _=std::thread::Builder::new().name("frame-watchdog".into()).spawn(move||{
 let mut last=None;
 while !quit.load(Relaxed){
 std::thread::sleep(Duration::from_millis(500));
 let beat=BEAT.load(Relaxed);let age=(ORIGIN.elapsed().as_millis() as u64).saturating_sub(beat);
 if quit.load(Relaxed)||FRAME.load(Relaxed)==0||age<5000||last==Some(beat){continue;}
 last=Some(beat);STALLS.fetch_add(1,Relaxed);
 if let Some(base)=crate::crash_report::user_data_directory(){
 let root=base.join("reports");let _=std::fs::create_dir_all(&root);
 let report=json!({"event":"heartbeat_timeout","threshold_ms":5000,"age_ms":age,"frame":FRAME.load(Relaxed),"build":crate::CLIENT_BUILD,"revision":option_env!("OTERYN_DIAGNOSTIC_REVISION"),"unix_sec":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()});
 let _=std::fs::write(root.join("last-stall.json"),report.to_string());
 }
 }
 });
        Self(stop)
    }
}
