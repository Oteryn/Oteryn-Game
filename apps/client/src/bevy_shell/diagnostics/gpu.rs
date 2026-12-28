//! Asynchronous wgpu pass diagnostics. No queue waits or explicit device polling.
//! Frame numbers describe when Bevy delivered a readback, not when it was submitted.
//! Pass durations may overlap, so they are not added into a fictitious frame time.
use bevy::{
    diagnostic::{DiagnosticsStore, FrameCount},
    platform::time::Instant,
    prelude::*,
    render::{diagnostic::RenderDiagnosticsPlugin, renderer::RenderDevice, settings::WgpuFeatures},
};
use serde_json::{Value, json};
use std::sync::Mutex;

const PASSES: [(&str, &str); 4] = [
    ("main_opaque_pass_2d", "opaque_2d"),
    ("main_transparent_pass_2d", "transparent_2d"),
    ("ui", "ui"),
    ("upscaling", "upscaling"),
];
const MAX_READBACKS: usize = 2048;

#[derive(Default)]
struct Pass {
    last_time: Option<Instant>,
    latest_frame: Option<u32>,
    us: Vec<f64>,
    vertices: Option<u64>,
    fragments: Option<u64>,
    dropped: u32,
}
#[derive(Default)]
struct Gpu {
    timestamps: bool,
    pass_timestamps: bool,
    statistics: bool,
    passes: [Pass; 4],
}
static DATA: Mutex<Option<Gpu>> = Mutex::new(None);

pub(in crate::bevy_shell) fn install(app: &mut App) {
    // WgpuSettingsPriority::Functionality negotiates these capabilities on native
    // devices by default. Don't require unadvertised features on legacy adapters.
    if !app.is_plugin_added::<RenderDiagnosticsPlugin>() {
        app.add_plugins(RenderDiagnosticsPlugin);
    }
    app.add_systems(Update, read);
}

fn read(device: Option<Res<RenderDevice>>, store: Res<DiagnosticsStore>, frame: Res<FrameCount>) {
    let Some(device) = device else { return };
    let Ok(mut guard) = DATA.try_lock() else {
        return;
    };
    let data = guard.get_or_insert_with(Gpu::default);
    let features = device.features();
    data.timestamps = features
        .contains(WgpuFeatures::TIMESTAMP_QUERY | WgpuFeatures::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    data.pass_timestamps =
        data.timestamps && features.contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_PASSES);
    data.statistics = features.contains(WgpuFeatures::PIPELINE_STATISTICS_QUERY);
    for diag in store.iter() {
        let path = diag.path().as_str();
        let Some((parent, metric)) = path.rsplit_once('/') else {
            continue;
        };
        if !parent.starts_with("render/") {
            continue;
        }
        let Some((_, name)) = parent.rsplit_once('/') else {
            continue;
        };
        let Some(idx) = PASSES.iter().position(|(id, _)| *id == name) else {
            continue;
        };
        let Some(m) = diag.measurement() else {
            continue;
        };
        if !m.value.is_finite() || m.value < 0.0 || m.time.elapsed().as_millis() > 1000 {
            continue;
        }
        let pass = &mut data.passes[idx];
        match metric {
            "elapsed_gpu" if pass.last_time != Some(m.time) => {
                pass.last_time = Some(m.time);
                pass.latest_frame = Some(frame.0);
                if pass.us.len() < MAX_READBACKS {
                    pass.us.push(m.value * 1000.0)
                } else {
                    pass.dropped += 1
                }
            }
            "vertex_shader_invocations" => pass.vertices = Some(m.value as u64),
            "fragment_shader_invocations" => pass.fragments = Some(m.value as u64),
            _ => {}
        }
    }
}

fn percentile(sorted: &[f64], pct: usize) -> Option<f64> {
    let rank = (sorted.len() * pct).div_ceil(100);
    sorted.get(rank.checked_sub(1)?).copied()
}

pub(super) fn sample() -> Value {
    let Ok(mut guard) = DATA.lock() else {
        return json!({"gpu_probe":"unavailable"});
    };
    let Some(data) = guard.as_mut() else {
        return json!({"gpu_probe":"no_device"});
    };
    let mut out = json!({
        "timestamp_queries":data.timestamps,
        "timestamps_inside_pass":data.pass_timestamps,
        "pipeline_statistics":data.statistics,
    });
    let mut received = false;
    for (p, (_, label)) in data.passes.iter_mut().zip(PASSES) {
        p.us.sort_unstable_by(f64::total_cmp);
        let count = p.us.len();
        received |= count > 0;
        out[format!("{label}_samples")] = json!(count);
        for pct in [50, 95] {
            let value = percentile(&p.us, pct);
            out[format!("{label}_p{pct}_us")] = json!(value);
        }
        if count > 0 {
            out[format!("{label}_received_frame")] = json!(p.latest_frame);
        }
        if let Some(n) = p.vertices.take() {
            out[format!("{label}_vertices")] = json!(n)
        }
        if let Some(n) = p.fragments.take() {
            out[format!("{label}_fragments")] = json!(n)
        }
        if p.dropped > 0 {
            out[format!("{label}_skipped")] = json!(p.dropped)
        }
        p.dropped = 0;
        p.us.clear();
    }
    out["gpu_probe"] = json!(if received {
        "wgpu"
    } else if data.timestamps {
        "waiting"
    } else {
        "unsupported"
    });
    out
}

#[cfg(test)]
mod tests {
    use super::percentile;
    #[test]
    fn missing_gpu_samples_are_not_zero_and_p95_is_nearest_rank() {
        assert_eq!(percentile(&[], 95), None);
        assert_eq!(percentile(&[0.0], 95), Some(0.0));
        let us: Vec<_> = (1..=20).map(f64::from).collect();
        assert_eq!(percentile(&us, 50), Some(10.0));
        assert_eq!(percentile(&us, 95), Some(19.0));
    }
}
