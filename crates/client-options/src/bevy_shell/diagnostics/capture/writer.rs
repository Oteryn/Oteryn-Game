use super::*;
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const LIMIT: u64 = 100 * 1024 * 1024;
struct Session {
    bench: super::compare::Bench,
    dir: PathBuf,
    size: u64,
    count: u64,
    frames: u64,
    peak: u64,
    started: Instant,
}
fn create(root: &Path, kind: &str) -> Result<Session> {
    fs::create_dir_all(root)?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_millis();
    let dir = root.join(format!("{kind}-{stamp}-{}.partial", std::process::id()));
    fs::create_dir(&dir)?;
    fs::write(dir.join("manifest.json"),json!({"schema":"oteryn.diagnostics.v1","build":crate::CLIENT_BUILD,"source_revision":option_env!("OTERYN_DIAGNOSTIC_REVISION"),"debug_assertions":cfg!(debug_assertions),"parallel":cfg!(any(windows,feature="parallel-ecs")),"system_profile":cfg!(feature="system-profile"),"os":std::env::consts::OS,"export_unix_ms":stamp as u64,"clock":"microseconds since diagnostics start","kind":kind,"ecs":"inclusive spans, possibly overlapping; 240 frames","metrics":"null means unavailable; log buckets cover prior sample interval"}).to_string())?;
    fs::write(
        dir.join("frames.csv"),
        "id,t_us,dt_us,focus,pre_us,owner_us,update_us,layout_post_us,pace_us,outside_us\n",
    )?;
    Ok(Session {
        bench: Default::default(),
        dir,
        size: 0,
        count: 0,
        frames: 0,
        peak: 0,
        started: Instant::now(),
    })
}
impl Session {
    fn append(&mut self, name: &str, data: &[u8]) -> Result<()> {
        self.size += data.len() as u64;
        if self.size > LIMIT {
            return Err("limit".into());
        }
        super::super::timed("report_write", || {
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.dir.join(name))?
                .write_all(data)
                .map(|()| data.len())
        })?;
        Ok(())
    }
    fn write(&mut self, b: &Batch) -> Result<()> {
        self.bench.add(b);
        let mut frames = Vec::new();
        for f in &b.frames {
            let [a, c, d, e, g, h] = f.stages;
            writeln!(
                frames,
                "{},{},{},{},{a},{c},{d},{e},{g},{h}",
                f.id, f.t, f.dt, f.focus
            )?;
            self.peak = self.peak.max(f.dt);
        }
        self.append("frames.csv", &frames)?;
        self.append("samples.jsonl", format!("{}\n", b.sample).as_bytes())?;
        let mut events = Vec::new();
        for e in &b.events {
            writeln!(events, "{e}")?;
        }
        self.append("events.jsonl", &events)?;
        if let Some(csv) = &b.systems {
            self.append(&format!("systems-{}.csv", self.count), csv.as_bytes())?;
        }
        self.frames += b.frames.len() as u64;
        self.count += 1;
        Ok(())
    }
    fn finish(mut self) -> Result<String> {
        let comparison = self
            .bench
            .finish(self.dir.parent().ok_or("report directory")?);
        fs::write(self.dir.join("comparison.json"), comparison.to_string())?;
        fs::write(self.dir.join("summary.json"),json!({"sample_count":self.count,"frames":self.frames,"max_frame_us":self.peak,"bytes_before_compression":self.size}).to_string())?;
        let output = self.dir.with_extension("zip");
        let temp = self.dir.with_extension("writing");
        let mut z = zip::ZipWriter::new(File::create_new(&temp)?);
        for item in fs::read_dir(&self.dir)? {
            let file = item?;
            let name = file.file_name().to_string_lossy().into_owned();
            if !file.file_type()?.is_file()
                || !(matches!(
                    name.as_str(),
                    "frames.csv"
                        | "manifest.json"
                        | "events.jsonl"
                        | "samples.jsonl"
                        | "comparison.json"
                        | "summary.json"
                ) || (name.starts_with("systems-") && name.ends_with(".csv")))
            {
                continue;
            }
            z.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )?;
            io::copy(&mut File::open(file.path())?, &mut z)?;
        }
        z.finish()?.sync_all()?;
        fs::rename(temp, &output)?;
        let _ = fs::remove_dir_all(&self.dir);
        Ok(format!(
            "Zapisano {}",
            output.file_name().unwrap_or_default().to_string_lossy()
        ))
    }
}
fn trim(root: &Path) {
    if let Ok(files) = fs::read_dir(root) {
        let mut list = files
            .flatten()
            .filter(|x| {
                x.file_name().to_string_lossy().starts_with("automatic-")
                    && x.path().extension().is_some_and(|s| s == "zip")
            })
            .collect::<Vec<_>>();
        list.sort_by_key(|x| x.file_name());
        let mut used = 0;
        for f in list.iter().rev() {
            used += f.metadata().map_or(0, |x| x.len());
            if used > 5 * LIMIT {
                let _ = fs::remove_file(f.path());
            }
        }
    }
}
pub(super) fn run(rx: Receiver<Msg>, tx: mpsc::Sender<Reply>) {
    let Some(root) = crate::crash_report::user_data_directory().map(|p| p.join("reports")) else {
        return;
    };
    record(
        &root,
        |root| super::super::folder_command(root).spawn(),
        rx,
        tx,
    );
}
fn record(
    root: &Path,
    open: impl Fn(&Path) -> io::Result<std::process::Child>,
    rx: Receiver<Msg>,
    tx: mpsc::Sender<Reply>,
) {
    let mut ring = VecDeque::<Batch>::new();
    let mut active: Option<Session> = None;
    let mut last_systems = None;
    let mut machine = Value::Null;
    let mut measured = 0;
    if fs::read_dir(root).is_ok_and(|it| {
        it.flatten()
            .any(|e| e.path().extension().is_some_and(|x| x == "partial"))
    }) {
        let _ = tx.send(Reply::State(
            false,
            "W folderze jest przerwany zapis .partial".into(),
        ));
    }
    while let Ok(msg) = rx.recv() {
        // Only a sample that cannot be written ends the recording: a folder that does not open
        // or a separate report that fails leaves it running.
        let sample = matches!(msg, Msg::Data(_));
        let result = (|| -> Result<Option<String>> {
            match msg {
                Msg::Data(mut b) => {
                    let now = b.sample["t_us"].as_u64().unwrap_or_default();
                    if b.systems.is_some() {
                        last_systems = b.systems.clone()
                    }
                    while ring.front().is_some_and(|x| {
                        now.saturating_sub(x.sample["t_us"].as_u64().unwrap_or_default())
                            >= 60_000_000
                    }) {
                        ring.pop_front();
                    }
                    if now - measured >= 850000 || machine.is_null() {
                        measured = now;
                        machine = super::super::machine::sample();
                        let _ = tx.send(Reply::Machine(machine.clone()));
                    }
                    b.sample["machine"] = machine.clone();
                    b.sample["machine_t_us"] = json!(measured);
                    ring.push_back(b);
                    if let Some(session) = active.as_mut() {
                        if let Some(last) = ring.back() {
                            session.write(last)?
                        }
                        if (session.started.elapsed() >= Duration::from_secs(600)
                            || session.size > LIMIT - 4 * 1024 * 1024)
                            && let Some(s) = active.take()
                        {
                            return Ok(Some(s.finish()?));
                        }
                    }
                }
                Msg::Command(cmd, t, id) => match cmd.as_str() {
                    "folder" => {
                        fs::create_dir_all(root)?;
                        let mut child = open(root)?;
                        std::thread::spawn(move || {
                            let _ = child.wait();
                        });
                    }
                    "record" if active.is_none() => {
                        let mut session = create(root, "record")?;
                        session.append(
                            "events.jsonl",
                            format!("{}\n", json!({"t_us":t,"frame":id,"type":"start"})).as_bytes(),
                        )?;
                        active = Some(session);
                        return Ok(Some("Nagrywanie · maks. 10 min / 100 MiB".into()));
                    }
                    "stop" => {
                        if let Some(mut session) = active.take() {
                            session.append(
                                "events.jsonl",
                                format!("{}\n", json!({"t_us":t,"frame":id,"type":"stop"}))
                                    .as_bytes(),
                            )?;
                            return Ok(Some(session.finish()?));
                        }
                    }
                    "save" | "automatic" => {
                        if ring.is_empty() {
                            return Ok(Some("Brak pełnej sekundy pomiaru".into()));
                        }
                        let mut session = create(root, &cmd)?;
                        for b in &ring {
                            session.write(b)?
                        }
                        if !ring.iter().any(|b| b.systems.is_some())
                            && let Some(csv) = &last_systems
                        {
                            session.append("systems-previous.csv", csv.as_bytes())?
                        }
                        let name = session.finish()?;
                        if cmd == "automatic" {
                            trim(root)
                        }
                        return Ok(Some(name));
                    }
                    _ => {}
                },
            }
            Ok(None)
        })();
        match result {
            Ok(Some(v)) => {
                let _ = tx.send(Reply::State(active.is_some(), v));
            }
            Err(e) => {
                if sample {
                    active = None;
                }
                let _ = tx.send(Reply::State(
                    active.is_some(),
                    format!(
                        "Błąd raportu · {}",
                        e.downcast_ref::<io::Error>()
                            .map_or("ZIP / limit", |_| "I/O")
                    ),
                ));
            }
            _ => {}
        }
    }
    if let Some(session) = active {
        let _ = session.finish();
    }
}

#[cfg(test)]
#[test]
fn a_report_folder_that_does_not_open_leaves_the_recording_running() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let (send, rx) = mpsc::sync_channel(16);
    let (tx, replies) = mpsc::channel();
    let sample = |t: u64| {
        Msg::Data(Batch {
            sample: json!({"t_us": t}),
            frames: Vec::new(),
            events: Vec::new(),
            systems: None,
        })
    };
    let command = |name: &str| Msg::Command(name.into(), 1, 1);
    for msg in [
        command("record"),
        sample(1),
        command("folder"),
        sample(2),
        command("stop"),
    ] {
        send.send(msg)?;
    }
    drop(send);
    let missing = |_: &Path| Err(io::ErrorKind::NotFound.into());
    record(folder.path(), missing, rx, tx);
    let states: Vec<_> = replies
        .iter()
        .filter_map(|reply| match reply {
            Reply::State(active, _) => Some(active),
            Reply::Machine(_) => None,
        })
        .collect();
    assert_eq!(states, [true, true, false]);
    let names: Vec<_> = fs::read_dir(folder.path())?
        .flatten()
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "zip"))
        .collect();
    assert_eq!(names.len(), 1, "the stopped recording is a report");
    Ok(())
}
