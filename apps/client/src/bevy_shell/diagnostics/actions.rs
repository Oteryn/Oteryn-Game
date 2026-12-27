//! Numeric, bounded action traces. No raw input values or game payloads.
//! "UI opportunity" is the end of the first full frame following mailbox
//! publication; actual scanout and the rendered result are not observable here.
use bevy::prelude::*;
use serde_json::{Value, json};
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering::Relaxed},
};
use std::time::Instant;

static FRAME: AtomicU64 = AtomicU64::new(0);
static NEXT: AtomicU64 = AtomicU64::new(1);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static BACKLOG: AtomicU64 = AtomicU64::new(0);
static INPUT: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
static PENDING: Mutex<Vec<Done>> = Mutex::new(Vec::new());
static READY: Mutex<Vec<Done>> = Mutex::new(Vec::new());
const LIMIT: usize = 2048;
#[derive(Debug)]
pub(crate) struct Trace {
    id: u64,
    class: &'static str,
    capability: u64,
    kind: u64,
    queued: Option<Instant>,
    dispatch: Option<Instant>,
    reply: Option<Instant>,
    input_edge: Option<Instant>,
    created_frame: u64,
}
struct Done {
    trace: Trace,
    published: Instant,
    at: u64,
    ui: Option<(u64, Instant)>,
    outcome: &'static str,
}

pub(crate) fn install(app: &mut App) {
    app.add_systems(
        PreUpdate,
        input
            .after(bevy::input::InputSystems)
            .before(super::super::poll_owner),
    )
    .add_systems(Last, complete);
}
fn input(keys: Option<Res<ButtonInput<KeyCode>>>, mouse: Option<Res<ButtonInput<MouseButton>>>) {
    if keys.is_some_and(|k| {
        k.get_just_pressed().next().is_some() || k.get_just_released().next().is_some()
    }) || mouse.is_some_and(|m| {
        m.get_just_pressed().next().is_some() || m.get_just_released().next().is_some()
    }) {
        if let Ok(mut edge) = INPUT.lock() {
            *edge = Some((FRAME.load(Relaxed), Instant::now()));
        }
    }
}
pub(crate) fn frame() {
    FRAME.fetch_add(1, Relaxed);
}
pub(crate) fn depth(n: usize) {
    BACKLOG.fetch_max(n as u64, Relaxed);
}
impl Trace {
    pub(crate) fn queued(class: &'static str, capability: u64, kind: u64) -> Self {
        let created_frame = FRAME.load(Relaxed);
        let input_edge = INPUT
            .lock()
            .ok()
            .and_then(|a| *a)
            .filter(|(f, _)| *f == created_frame)
            .map(|(_, t)| t);
        Self {
            id: NEXT.fetch_add(1, Relaxed),
            class,
            capability,
            kind,
            queued: Some(Instant::now()),
            dispatch: None,
            reply: None,
            input_edge,
            created_frame,
        }
    }
    pub(crate) fn direct(class: &'static str, capability: u64, kind: u64, start: Instant) -> Self {
        let mut trace = Self::queued(class, capability, kind);
        trace.queued = None;
        trace.input_edge = None;
        trace.dispatch = Some(start);
        trace
    }
    pub(crate) fn dispatched(&mut self) {
        self.dispatch = Some(Instant::now());
    }
    pub(crate) fn answered(&mut self) {
        self.reply = Some(Instant::now());
    }
    pub(crate) fn publish(self, outcome: &'static str) {
        let published = Instant::now();
        if let Ok(mut p) = PENDING.lock()
            && p.len() < LIMIT
        {
            p.push(Done {
                trace: self,
                published,
                at: FRAME.load(Relaxed),
                ui: None,
                outcome,
            });
            return;
        }
        DROPPED.fetch_add(1, Relaxed);
    }
}
fn complete() {
    let f = FRAME.load(Relaxed);
    let now = Instant::now();
    if let Ok(mut pending) = PENDING.lock()
        && !pending.is_empty()
        && let Ok(mut ready) = READY.lock()
    {
        let mut i = 0;
        while i < pending.len() {
            if pending[i].at >= f {
                i += 1;
                continue;
            }
            let mut row = pending.swap_remove(i);
            if ready.len() < LIMIT {
                row.ui = Some((f, now));
                ready.push(row);
            } else {
                DROPPED.fetch_add(1, Relaxed);
            }
        }
    }
}
fn us(start: Instant, end: Instant) -> u64 {
    end.saturating_duration_since(start).as_micros() as u64
}
pub(crate) fn sample() -> Value {
    let rows = READY
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default();
    let records = rows
        .into_iter()
        .map(|d| {
            let a = d.trace;
            let start = a.queued.or(a.dispatch).unwrap_or(d.published);
            json!({
            "id":a.id,"class":a.class,"capability":a.capability,"kind":a.kind,
            "created_frame":a.created_frame,"publish_frame":d.at,"ui_frame":d.ui.map(|(f,_)|f),
            "same_frame_input_to_queue_us":a.input_edge.zip(a.queued).map(|(x,y)|us(x,y)),
            "queue_us":a.queued.zip(a.dispatch).map(|(x,y)|us(x,y)),
            "dispatch_to_reply_us":a.dispatch.zip(a.reply).map(|(x,y)|us(x,y)),
            "reply_to_publish_us":a.reply.map(|x|us(x,d.published)),
            "publish_to_ui_us":d.ui.map(|(_,y)|us(d.published,y)),
            "start_to_ui_us":d.ui.map(|(_,y)|us(start,y)),
            "outcome":d.outcome
            })
        })
        .collect::<Vec<_>>();
    json!({"records":records,"dropped":DROPPED.swap(0,Relaxed),"peak_fifo_at_dequeue":BACKLOG.swap(0,Relaxed),
 "ui_boundary":"Last of next full Bevy frame, not scanout",
 "input_boundary":"same-frame input edge only, not causal attribution"})
}
