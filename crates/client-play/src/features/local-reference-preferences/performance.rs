//! Local frame pacing and measured presentation statistics. No simulated network samples.
use oteryn_client_ui::localization::{Language, current};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PerformanceSettings {
    pub foreground_fps: u16,
    pub background_fps: u16,
    pub show_fps: bool,
    pub show_latency: bool,
}
impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            foreground_fps: 0,
            background_fps: 15,
            show_fps: true,
            show_latency: true,
        }
    }
}
impl PerformanceSettings {
    pub fn valid(self) -> bool {
        self.foreground_fps <= 500 && (1..=500).contains(&self.background_fps)
    }
    pub fn interval(self, active: bool) -> Duration {
        let fps = if active {
            self.foreground_fps
        } else {
            self.background_fps
        };
        if fps == 0 {
            Duration::ZERO
        } else {
            Duration::from_nanos(1_000_000_000 / u64::from(fps))
        }
    }
}
#[derive(Debug)]
pub struct FramePacer {
    focused: bool,
    occluded: bool,
    last_frame: Option<Instant>,
    last_redraw: Option<Instant>,
    sample_start: Option<Instant>,
    frames: u64,
    fps: Option<u64>,
    range: Option<(u64, u64)>,
    window_max: Duration,
    max_frame: Option<Duration>,
}
impl Default for FramePacer {
    fn default() -> Self {
        Self {
            focused: true,
            occluded: false,
            last_frame: None,
            last_redraw: None,
            sample_start: None,
            frames: 0,
            fps: None,
            range: None,
            window_max: Duration::ZERO,
            max_frame: None,
        }
    }
}
impl FramePacer {
    pub fn focus(&mut self, focused: bool) {
        self.focused = focused;
    }
    pub fn occluded(&mut self, occluded: bool) {
        self.occluded = occluded;
    }
    pub fn deadline(&self, now: Instant, settings: PerformanceSettings) -> Instant {
        self.last_redraw
            .and_then(|at| at.checked_add(settings.interval(self.focused && !self.occluded)))
            .unwrap_or(now)
    }
    pub fn due(&self, now: Instant, settings: PerformanceSettings) -> bool {
        now >= self.deadline(now, settings)
    }
    pub fn begin_redraw(&mut self, now: Instant, settings: PerformanceSettings) -> bool {
        if !self.due(now, settings) {
            return false;
        }
        self.last_redraw = Some(now);
        true
    }
    /// Called only after a successful presentation, never merely a redraw request.
    pub fn presented(&mut self, now: Instant) {
        if let Some(previous) = self.last_frame {
            self.window_max = self.window_max.max(now.saturating_duration_since(previous));
        }
        self.last_frame = Some(now);
        let Some(start) = self.sample_start else {
            self.sample_start = Some(now);
            return;
        };
        self.frames = self.frames.saturating_add(1);
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= Duration::from_secs(1) {
            self.fps = Some(
                u64::try_from(u128::from(self.frames) * 1_000_000_000 / elapsed.as_nanos().max(1))
                    .unwrap_or(u64::MAX),
            );
            if let Some(fps) = self.fps {
                let (min, max) = self.range.unwrap_or((fps, fps));
                self.range = Some((min.min(fps), max.max(fps)));
            }
            self.max_frame = Some(self.window_max);
            self.window_max = Duration::ZERO;
            self.frames = 0;
            self.sample_start = Some(now);
        }
    }
    /// The last one-second sample: frames per second and the longest frame interval in it,
    /// while frames are still being presented.
    pub fn measured(&self, now: Instant) -> Option<(u64, Duration)> {
        let fresh = self
            .last_frame
            .is_some_and(|at| now.saturating_duration_since(at) <= Duration::from_secs(2));
        self.fps.zip(self.max_frame).filter(|_| fresh)
    }
    #[cfg(bevy_shell)]
    pub fn fps_range(&self) -> Option<(u64, u64)> {
        self.range
    }
    #[cfg(bevy_shell)]
    pub fn reset_range(&mut self) {
        self.range = None;
    }
    pub fn indicator(
        &self,
        now: Instant,
        settings: PerformanceSettings,
        latency: Option<(Instant, Duration)>,
    ) -> Option<String> {
        let mut parts = Vec::new();
        if settings.show_fps {
            let fresh = self
                .last_frame
                .is_some_and(|at| now.saturating_duration_since(at) <= Duration::from_secs(2));
            let value = self
                .fps
                .filter(|_| fresh)
                .map_or_else(|| "—".into(), |value| value.to_string());
            parts.push(format!("FPS: {value}"));
        }
        if settings.show_latency {
            // The answer time of the last command stays while the player only stands.
            let value = latency.map_or_else(
                || "—".into(),
                |(_, duration)| {
                    let ms = duration.as_millis();
                    let [low, medium, high] = lag_classes(current());
                    let class = match ms {
                        0..250 => low,
                        250..500 => medium,
                        _ => high,
                    };
                    format!("{ms} ms ({class})")
                },
            );
            parts.push(format!("Ping: {value}"));
        }
        (!parts.is_empty()).then(|| parts.join(" | "))
    }
}
/// Low, medium and high lag, as the indicator names them.
fn lag_classes(language: Language) -> [&'static str; 3] {
    match language {
        Language::En => ["Low lag", "Medium lag", "High lag"],
        Language::De => [
            "geringe Verzögerung",
            "mittlere Verzögerung",
            "hohe Verzögerung",
        ],
        Language::Es => ["retraso bajo", "retraso medio", "retraso alto"],
        Language::Pl => ["małe opóźnienie", "średnie opóźnienie", "duże opóźnienie"],
        Language::Pt => ["atraso baixo", "atraso médio", "atraso alto"],
        Language::Sv => ["låg fördröjning", "medelhög fördröjning", "hög fördröjning"],
    }
}
impl crate::play::PlayLink {
    pub fn performance_command_latency(&self) -> Option<(Instant, Duration)> {
        crate::play::mailbox::lock(&self.mailbox).command_latency
    }

    /// The ping the player reads: the round trip of the connection when the system knows it.
    /// The answer to a command also holds the work of the server, so it stands in only when the
    /// round trip is unknown. A step never counts: the server keeps its answer until the step
    /// is due.
    #[cfg(bevy_shell)]
    pub fn ping(&self) -> Option<(Instant, Duration)> {
        self.performance_command_latency().map(|answer| {
            crate::traffic::monitor::latest()
                .and_then(|stats| stats.round_trip())
                .unwrap_or(answer)
        })
    }
}
impl crate::play::Outbox {
    pub(in crate::play) fn performance_reset(&self) {
        crate::play::mailbox::lock(&self.0).command_latency = None;
    }
    pub fn performance_command_result(&self, elapsed: Duration) {
        crate::play::mailbox::lock(&self.0).command_latency = Some((Instant::now(), elapsed));
    }
}

impl From<super::FramePreferences> for PerformanceSettings {
    fn from(value: super::FramePreferences) -> Self {
        Self {
            foreground_fps: value.foreground,
            background_fps: value.background,
            show_fps: value.show_fps,
            show_latency: value.show_latency,
        }
    }
}
impl super::ReferencePreferences {
    pub fn render_performance(&self) -> PerformanceSettings {
        if self.frames == super::FramePreferences::default()
            && self.performance != PerformanceSettings::default()
        {
            self.performance
        } else {
            let mut frames = self.frames;
            if frames == super::FramePreferences::default() {
                frames.foreground = self.foreground_fps;
                frames.background = self.background_fps;
            }
            frames.into()
        }
    }
}

impl From<PerformanceSettings> for super::FramePreferences {
    fn from(value: PerformanceSettings) -> Self {
        Self {
            foreground: value.foreground_fps,
            background: value.background_fps,
            show_fps: value.show_fps,
            show_latency: value.show_latency,
        }
    }
}
