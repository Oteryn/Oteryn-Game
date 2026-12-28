//! No payloads, character IDs or raw log messages cross the diagnostics boundary.
use super::super::owner::HostOwner;
use bevy::{prelude::*, render::renderer::RenderAdapterInfo, window::PrimaryWindow};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        Mutex,
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};
#[path = "compare.rs"]
mod compare;
mod writer;
#[derive(Resource, Default)]
pub(super) struct Dashboard {
    pub pages: Vec<(String, String)>,
    pub status: String,
    pub action: Option<String>,
    pub recording: bool,
    pub auto: bool,
}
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
static ISSUES: Mutex<Vec<(&str, &str, u64, String)>> = Mutex::new(Vec::new());
pub(super) fn issue(level: &'static str, line: &str, site: &str) {
    let code = [
        "wgpu",
        "device lost",
        "mesh",
        "texture",
        "audio",
        "asset",
        "network",
        "timeout",
        "connection",
        "login",
        "panic",
        "ECS",
        "window",
        "shader",
        "render",
        "disk",
        "socket",
        "TLS",
    ]
    .into_iter()
    .find(|x| line.contains(x))
    .unwrap_or("other");
    if let Ok(mut a) = ISSUES.try_lock() {
        if let Some(e) = a
            .iter_mut()
            .find(|x| x.0 == level && x.1 == code && x.3 == site)
        {
            e.2 += 1
        } else if a.len() < 128 {
            a.push((level, code, 1, site.to_owned()))
        }
    }
}
#[derive(Default, Clone, Copy)]
struct Frame {
    id: u64,
    t: u64,
    dt: u64,
    stages: [u64; 6],
    focus: bool,
}
#[derive(Clone)]
struct Batch {
    sample: Value,
    frames: Vec<Frame>,
    events: Vec<Value>,
    systems: Option<std::sync::Arc<String>>,
}
enum Msg {
    Data(Batch),
    Command(String, u64, u64),
}
enum Reply {
    Machine(Value),
    State(bool, String),
}
struct State {
    heap: super::health::History,
    start: Instant,
    last: Instant,
    at: Instant,
    id: u64,
    phase: &'static str,
    frames: Vec<Frame>,
    events: Vec<Value>,
    tx: Option<SyncSender<Msg>>,
    rx: Receiver<Reply>,
    thread: Option<std::thread::JoinHandle<()>>,
    machine: Value,
    history: VecDeque<String>,
    ecs: String,
    loss: u64,
    auto_until: Option<u64>,
}
impl Default for State {
    fn default() -> Self {
        let (send, recv) = mpsc::sync_channel(16);
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("diagnostics-io".into())
            .spawn(move || writer::run(recv, tx))
            .ok();
        let now = Instant::now();
        Self {
            heap: Default::default(),
            start: now,
            last: now,
            at: now,
            id: 0,
            phase: "",
            frames: Vec::new(),
            events: Vec::new(),
            tx: Some(send),
            rx,
            thread,
            machine: Value::Null,
            history: VecDeque::new(),
            ecs: String::new(),
            loss: 0,
            auto_until: None,
        }
    }
}
impl Drop for State {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}
impl State {
    fn send(&mut self, msg: Msg, d: &mut Dashboard) {
        if !self.tx.as_ref().is_some_and(|x| x.try_send(msg).is_ok()) {
            self.loss += 1;
            d.status = "Błąd kolejki zapisu".into()
        }
    }
}
fn pretty(v: &Value, filter: impl Fn(&str) -> bool) -> String {
    v.as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| filter(k))
        .map(|(k, v)| {
            format!(
                "{:<30} {}",
                k,
                match v {
                    Value::Null => "—".into(),
                    Value::String(s) => s.clone(),
                    Value::Number(n) if n.is_f64() =>
                        format!("{:.2}", n.as_f64().unwrap_or_default()),
                    _ => v.to_string(),
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<Dashboard>()
        .add_systems(First, tick.after(super::super::frame_profile::begin));
}
#[allow(clippy::too_many_arguments)] // One capture tick samples every measured resource at the same frame.
fn tick(
    mut local: Local<Option<State>>,
    mut dash: ResMut<Dashboard>,
    owner: NonSend<HostOwner>,
    windows: Query<&Window, With<PrimaryWindow>>,
    adapter: Option<Res<RenderAdapterInfo>>,
    entities: &bevy::ecs::entity::Entities,
    nodes: Query<&Node>,
    texts: Query<&Text>,
    stage: Option<Res<super::super::frame_profile::Previous>>,
    last_crash: Res<super::LastCrash>,
) {
    let s = local.get_or_insert_with(State::default);
    let now = stage
        .as_ref()
        .and_then(|v| v.1)
        .unwrap_or_else(Instant::now);
    if s.id == 0 {
        s.start = now;
        s.at = now;
        s.last = now;
    }
    let t = now.duration_since(s.start).as_micros() as u64;
    let dt = now.duration_since(s.last).as_micros() as u64;
    s.last = now;
    s.id += 1;
    super::actions::frame();
    super::health::heartbeat(s.id);
    let w = windows.iter().next();
    let focus = w.is_some_and(|x| x.focused);
    if s.frames.len() >= 8192 {
        s.loss += 1;
    }
    if s.id > 1 && s.frames.len() < 8192 {
        s.frames.push(Frame {
            id: s.id,
            t,
            dt,
            focus,
            stages: stage.map(|v| v.0).unwrap_or_default(),
        })
    }
    while let Ok(r) = s.rx.try_recv() {
        match r {
            Reply::Machine(v) => s.machine = v,
            Reply::State(active, msg) => {
                dash.recording = active;
                dash.status = msg
            }
        }
    }
    let phase = super::lifecycle(&owner);
    let disconnected = s.phase == "playing" && phase != "playing";
    if phase != s.phase {
        s.events
            .push(json!({"t_us":t,"frame":s.id,"type":"phase","from":s.phase,"to":phase}));
        s.phase = phase;
    }
    if s.id == 1 && last_crash.0.is_some() {
        s.events.push(json!({"t_us":t,"type":"previous_crash"}))
    }
    if dash.auto && (disconnected || (focus && dt > 50000 && s.id > 60)) && s.auto_until.is_none() {
        s.auto_until = Some(t + 15_000_000);
        s.events
            .push(json!({"t_us":t,"frame":s.id,"type":"auto_trigger"}));
    }
    if s.auto_until.is_some_and(|v| v <= t) {
        s.send(Msg::Command("automatic".into(), t, s.id), &mut dash);
        s.auto_until = None;
    }
    let mut after = None;
    if let Some(action) = dash.action.take() {
        match action.as_str() {
            "auto" => {
                dash.auto = !dash.auto;
                if !dash.auto {
                    s.auto_until = None
                }
                dash.status = if dash.auto {
                    "Automatyczny zapis włączony"
                } else {
                    "Automatyczny zapis wyłączony"
                }
                .into()
            }
            "profile" => {
                #[cfg(feature = "system-profile")]
                {
                    super::super::system_profile::request();
                    s.events
                        .push(json!({"type":"profile_requested","frame":s.id,"t_us":t}));
                    dash.status = "Profilowanie ECS · 30 + 240 klatek".into();
                }
                #[cfg(not(feature = "system-profile"))]
                {
                    dash.status = "Wymagana kompilacja system-profile".into();
                }
            }
            "mark" => {
                s.events
                    .push(json!({"t_us":t,"frame":s.id,"type":"marker"}));
                dash.status = format!("Znacznik · klatka {}", s.id);
            }
            "save" | "stop" => {
                after = Some(action);
            }
            _ => {
                s.send(Msg::Command(action, t, s.id), &mut dash);
            }
        }
    }
    let elapsed = now.duration_since(s.at);
    if elapsed < Duration::from_secs(1) && after.is_none() {
        return;
    }
    s.at = now;
    let mut times = s.frames.iter().map(|f| f.dt).collect::<Vec<_>>();
    times.sort_unstable();
    let pct = |p: usize| {
        times
            .get((times.len() * p).div_ceil(100).saturating_sub(1))
            .copied()
    };
    let fps = times.len() as f64 / elapsed.as_secs_f64();
    let ui = json!({"entities":entities.count_spawned(),"ui_nodes":nodes.iter().count(),"text_nodes":texts.iter().count()});
    let frame = json!({"fps":fps,"p50_us":pct(50),"p95_us":pct(95),"p99_us":pct(99),"max_us":times.last(),"over_5ms":times.iter().filter(|v|**v>5000).count(),"over_16ms":times.iter().filter(|v|**v>16667).count(),"over_33ms":times.iter().filter(|v|**v>33000).count(),"over_50ms":times.iter().filter(|v|**v>50000).count(),"focused":focus,"vsync":owner.settings.preferences.graphics.vsync,"window_px":w.map(|a|[a.physical_width(),a.physical_height()]),"present":w.map(|a|format!("{:?}",a.present_mode))});
    let mut gpu = json!({"adapter":adapter.as_ref().map(|v|v.name.clone()),"backend":adapter.as_ref().map(|v|format!("{:?}",v.backend)),"driver":adapter.as_ref().map(|v|v.driver_info.clone())});
    if let (Some(dst), Value::Object(src)) = (gpu.as_object_mut(), super::gpu::sample()) {
        dst.extend(src);
    }
    let mut net = super::network::sample();
    let actions = super::actions::sample();
    let assets = oteryn_client_assets::metrics::drain();
    let heap = s.heap.sample(phase);
    let stalls = super::health::stalls();
    let cap = owner
        .settings
        .preferences
        .render_performance()
        .foreground_fps;
    let latency = owner
        .play
        .as_ref()
        .and_then(|v| v.link.performance_command_latency());
    net["command_ms"] = json!(latency.map(|(_, d)| d.as_secs_f64() * 1000.));
    net["command_age_ms"] = json!(latency.map(|(at, _)| at.elapsed().as_millis() as u64));
    if let Ok(mut issues) = ISSUES.lock() {
        for (level, code, count, site) in issues.drain(..) {
            if level == "ERROR" && dash.auto && s.auto_until.is_none() {
                s.auto_until = Some(t + 15_000_000);
                s.events
                    .push(json!({"t_us":t,"frame":s.id,"type":"auto_trigger"}));
            }
            s.events.push(json!({"t_us":t,"frame":s.id,"type":"log_bucket","level":level,"category":code,"site":site,"count":count}));
        }
    }
    for e in &s.events {
        let detail = match e["type"].as_str() {
            Some("phase") => format!(
                "{} -> {}",
                e["from"].as_str().unwrap_or_default(),
                e["to"].as_str().unwrap_or_default()
            ),
            Some("log_bucket") => format!(
                "{} x{}  {}  {}",
                e["level"].as_str().unwrap_or_default(),
                e["count"],
                e["category"].as_str().unwrap_or_default(),
                e["site"].as_str().unwrap_or_default()
            ),
            _ => e["type"].as_str().unwrap_or_default().into(),
        };
        s.history.push_front(format!(
            "{} s  #{}  {}",
            e["t_us"].as_u64().unwrap_or_default() / 1_000_000,
            e["frame"].as_u64().unwrap_or(s.id),
            detail
        ));
        s.history.truncate(40)
    }
    let mut commands = Vec::new();
    if let Ok(mut q) = EXCHANGES.lock() {
        for e in q.drain(..) {
            commands.push(json!({"start_us":e.start.saturating_duration_since(s.start).as_micros() as u64,"preflight_us":e.before.duration_since(e.start).as_micros() as u64,"exchange_us":e.done.duration_since(e.before).as_micros() as u64,"capability":e.cap,"kind":e.kind,"status":e.status}));
        }
    }
    net["feature_commands"] = json!(commands.len());
    let files = super::io_stats::take();
    #[cfg(not(feature = "system-profile"))]
    let systems = None;
    #[cfg(feature = "system-profile")]
    let mut systems = None;
    #[cfg(feature = "system-profile")]
    if let Some(csv) = super::super::system_profile::take() {
        s.ecs = csv
            .lines()
            .skip(1)
            .take(100)
            .filter_map(|row| {
                let v = row.splitn(6, ',').collect::<Vec<_>>();
                if v.len() < 6 || v[2] == "0" {
                    return None;
                }
                Some(format!(
                    "{:>8} {:>10} {:>10}  {}",
                    v[2],
                    v[3],
                    v[4],
                    v[5].trim_matches('"')
                        .rsplit("::")
                        .take(3)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<Vec<_>>()
                        .join("::")
                ))
            })
            .collect::<Vec<_>>()
            .join("\n");
        s.events
            .push(json!({"type":"profile_ready","frame":s.id,"t_us":t}));
        systems = Some(std::sync::Arc::new(csv));
        dash.status = "Profil ECS gotowy · zapisz raport".into();
    }
    let all = |_: &str| true;
    let disk = |k: &str| k.starts_with("io_") || k.starts_with("disk_");
    dash.pages = vec![
        (
            "Skrót".into(),
            format!(
                "Oteryn  ·  {}  ·  {}\n{:.1} FPS   p95  {:.2} ms   cel 5 ms\nBufor {} / 60 s   Utracone serie {}\n\n{}\n\n{}",
                crate::CLIENT_BUILD,
                phase,
                fps,
                pct(95).unwrap_or(0) as f64 / 1000.,
                (t / 1_000_000).min(60),
                s.loss,
                pretty(&s.machine, |k| k.contains("pct")),
                pretty(&net, |k| k.contains("ms") || k.contains("per_s"))
            ),
        ),
        ("Klatki".into(), pretty(&frame, all)),
        (
            "ECS".into(),
            format!(
                "Wywołania   us/klatkę    maks us   System\n{}",
                if s.ecs.is_empty() {
                    "Uruchom profilowanie ECS."
                } else {
                    &s.ecs
                }
            ),
        ),
        (
            "GPU".into(),
            format!(
                "{}\n{}",
                pretty(&gpu, all),
                pretty(&s.machine, |k| k.starts_with("gpu"))
            ),
        ),
        ("UI".into(), pretty(&ui, all)),
        (
            "Sieć".into(),
            format!(
                "{}\n{}",
                pretty(&net, all),
                pretty(&actions, |k| k != "records")
            ),
        ),
        (
            "Komputer".into(),
            format!(
                "{}\n{}",
                pretty(&s.machine, |k| !disk(k)),
                pretty(&heap, all)
            ),
        ),
        (
            "Pliki".into(),
            format!(
                "I/O procesu obejmuje także inne urządzenia.\n{}\n{}\n{}",
                pretty(&s.machine, disk),
                pretty(&files, all),
                pretty(&assets, all)
            ),
        ),
        (
            "Błędy".into(),
            s.history.iter().cloned().collect::<Vec<_>>().join("\n"),
        ),
    ];
    let sample = json!({"t_us":t,"frame_id":s.id,"phase":phase,"window_us":elapsed.as_micros() as u64,"dropped_batches":s.loss,"frame":frame,"gpu":gpu,"network":net,"ui":ui,"machine":s.machine,"file_io":files,"commands":commands,"heap":heap,"assets":assets,"actions":actions,"stalls":stalls,"cap_fps":cap});
    let batch = Batch {
        sample,
        frames: std::mem::take(&mut s.frames),
        events: std::mem::take(&mut s.events),
        systems,
    };
    s.send(Msg::Data(batch), &mut dash);
    if let Some(action) = after {
        s.send(Msg::Command(action, t, s.id), &mut dash);
    }
}
