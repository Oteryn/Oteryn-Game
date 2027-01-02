//! Compare complete focused gameplay intervals with the last distinct build.
use super::{Batch, Value, json};
use std::path::Path;
#[derive(Default)]
pub(super) struct Bench {
    key: String,
    frames: Vec<u64>,
    mixed: bool,
    starting: bool,
    profiling: bool,
}
impl Bench {
    pub(super) fn add(&mut self, b: &Batch) {
        let s = &b.sample;
        if b.events.iter().any(|e| e["type"] == "profile_requested") {
            self.profiling = true;
        }
        let skip = self.profiling;
        if b.events.iter().any(|e| e["type"] == "profile_ready") {
            self.profiling = false;
        }
        if skip
            || s["phase"] != "playing"
            || s["frame"]["focused"] != true
            || b.frames.iter().any(|f| !f.focus)
        {
            self.starting = false;
            return;
        }
        if !self.starting {
            self.starting = true;
            return;
        }
        let key = json!([
            s["gpu"]["adapter"],
            s["gpu"]["backend"],
            s["frame"]["window_px"],
            s["frame"]["vsync"],
            s["frame"]["present"],
            s["cap_fps"]
        ])
        .to_string();
        if !self.key.is_empty() && self.key != key {
            self.mixed = true;
        }
        self.key = key;
        self.frames.extend(b.frames.iter().map(|f| f.dt));
    }
    pub(super) fn finish(&mut self, root: &Path) -> Value {
        if self.frames.len() < 120 || self.mixed {
            return json!({"status":"insufficient_or_mixed","count":self.frames.len()});
        }
        self.frames.sort_unstable();
        let n = self.frames.len();
        let rev = option_env!("OTERYN_DIAGNOSTIC_REVISION").unwrap_or(crate::CLIENT_BUILD);
        let current = json!({"revision":rev,"count":n,"settings":self.key,"fps":1e6*n as f64/self.frames.iter().sum::<u64>().max(1) as f64,"p95_us":self.frames[(95*n).div_ceil(100)-1],"p99_us":self.frames[(99*n).div_ceil(100)-1]});
        let path = root.join("benchmarks.json");
        let mut hist = std::fs::read(&path)
            .ok()
            .filter(|v| v.len() < 1_000_000)
            .and_then(|v| serde_json::from_slice::<Vec<Value>>(&v).ok())
            .unwrap_or_default();
        let mut out = json!({"current":current,"status":"baseline","scope":"focused playing intervals; scene and external load uncontrolled"});
        if let Some(old) = hist
            .iter()
            .rev()
            .find(|r| r["settings"] == self.key && r["revision"] != rev)
        {
            out["previous"] = old.clone();
            out["status"] = json!("compared");
            for name in ["fps", "p95_us", "p99_us"] {
                if let (Some(a), Some(b)) = (current[name].as_f64(), old[name].as_f64())
                    && b > 0.
                {
                    out[format!("{name}_delta_pct")] = json!((a / b - 1.) * 100.);
                }
            }
        }
        hist.retain(|v| v["revision"] != rev || v["settings"] != self.key);
        hist.push(current);
        if hist.len() > 64 {
            hist.drain(..hist.len() - 64);
        }
        if let Ok(bytes) = serde_json::to_vec(&hist) {
            out["saved"] = json!(std::fs::write(path, bytes).is_ok())
        }
        out
    }
}
