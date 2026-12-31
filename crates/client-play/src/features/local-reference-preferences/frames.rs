//! Local frame scheduling and measured presentation statistics.
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FramePreferences {
    pub foreground: u16,
    pub background: u16,
    pub show_fps: bool,
    pub show_latency: bool,
}
impl Default for FramePreferences {
    fn default() -> Self {
        Self {
            // OTClient draws as fast as the display: vsync on and no limit of its own.
            foreground: 0,
            background: 15,
            show_fps: true,
            show_latency: true,
        }
    }
}
impl FramePreferences {
    pub fn valid(self) -> bool {
        self.foreground <= 500 && (1..=500).contains(&self.background)
    }
    pub fn indicator(self, fps: Option<u32>, latency: Option<u32>) -> String {
        let mut labels = Vec::new();
        if self.show_fps {
            labels.push(fps.map_or_else(|| "FPS: measuring".into(), |fps| format!("FPS: {fps}")));
        }
        if self.show_latency {
            labels.push(latency.map_or_else(
                || "Latency: unavailable".into(),
                |ms| format!("Latency: ~{ms} ms"),
            ));
        }
        labels.join(" · ")
    }
}
#[derive(Debug, Default)]
pub struct FramePacer {
    last_request: Option<u64>,
    sample_start: Option<u64>,
    presented: u32,
    fps: Option<u32>,
}
impl FramePacer {
    /// Returns whether another redraw is due and the next monotonic nanosecond deadline.
    pub fn request(
        &mut self,
        now: u64,
        preferences: FramePreferences,
        focused: bool,
    ) -> (bool, u64) {
        let limit = if focused {
            preferences.foreground
        } else {
            preferences.background
        }
        .min(500);
        let period = if limit == 0 {
            0
        } else {
            1_000_000_000 / u64::from(limit)
        };
        let due = self
            .last_request
            .map_or(now, |last| last.saturating_add(period));
        if now >= due {
            self.last_request = Some(now);
            (true, now.saturating_add(period))
        } else {
            (false, due)
        }
    }
    /// Count only completed renderer presentations, never requested redraws.
    pub fn presented(&mut self, now: u64) {
        let Some(start) = self.sample_start else {
            self.sample_start = Some(now);
            return;
        };
        self.presented = self.presented.saturating_add(1);
        let elapsed = now.saturating_sub(start);
        if elapsed >= 1_000_000_000 {
            self.fps = Some(
                u32::try_from(u64::from(self.presented) * 1_000_000_000 / elapsed)
                    .unwrap_or(u32::MAX),
            );
            self.sample_start = Some(now);
            self.presented = 0;
        }
    }
    pub const fn fps(&self) -> Option<u32> {
        self.fps
    }
}
impl crate::play::PlayLink {
    pub fn performance_latency(&self) -> Option<u32> {
        crate::play::mailbox::lock(&self.mailbox)
            .spell_bar
            .bar
            .last_cooldown_observation()
            .and_then(|cooldowns| cooldowns.rtt_ms)
    }
}

impl super::ReferencePreferences {
    pub fn frame_interval(&self, focused: bool) -> std::time::Duration {
        let fps = if focused {
            self.foreground_fps
        } else {
            self.background_fps
        };
        if fps == 0 {
            return std::time::Duration::ZERO;
        }
        std::time::Duration::from_nanos(1_000_000_000 / u64::from(fps.min(500)))
    }

    /// One-time upgrade of a file written before `schema_version` 3. It holds the old defaults
    /// of 60 frames and hidden readouts, which are not a choice; any other value stays.
    pub(super) fn take_frame_defaults(&mut self) {
        let old = FramePreferences {
            foreground: 60,
            background: 15,
            show_fps: false,
            show_latency: false,
        };
        let mut shown = if self.frames != old {
            self.frames
        } else if self.performance != old.into() {
            self.performance.into()
        } else {
            FramePreferences {
                foreground: self.foreground_fps,
                background: self.background_fps,
                ..old
            }
        };
        if shown.foreground == old.foreground {
            shown.foreground = 0;
        }
        if !shown.show_fps && !shown.show_latency {
            shown.show_fps = true;
            shown.show_latency = true;
        }
        self.frames = shown;
        self.performance = shown.into();
        self.foreground_fps = shown.foreground;
        self.background_fps = shown.background;
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::play::{PreferenceStore, ReferencePreferences, SettingsState};
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A file as version 2 wrote it, with its limits and readouts.
    fn version_2(
        frames: FramePreferences,
    ) -> Result<ReferencePreferences, Box<dyn std::error::Error>> {
        let old = FramePreferences {
            foreground: 60,
            background: 15,
            show_fps: false,
            show_latency: false,
        };
        let saved = ReferencePreferences {
            frames,
            performance: old.into(),
            foreground_fps: 60,
            background_fps: 15,
            ..ReferencePreferences::default()
        };
        let mut file = serde_json::to_value(saved)?;
        file["schema_version"] = 2.into();
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        std::fs::write(&path, serde_json::to_vec(&file)?)?;
        Ok(PreferenceStore::load(path)?.preferences().clone())
    }

    #[test]
    fn the_player_sees_both_readouts_and_no_frame_limit_by_default() -> TestResult {
        let old = FramePreferences {
            foreground: 60,
            background: 15,
            show_fps: false,
            show_latency: false,
        };
        for preferences in [ReferencePreferences::default(), version_2(old)?] {
            let shown = preferences.render_performance();
            assert!(shown.show_fps && shown.show_latency);
            assert_eq!((shown.foreground_fps, shown.background_fps), (0, 15));
        }
        Ok(())
    }

    #[test]
    fn a_chosen_limit_and_a_chosen_readout_survive_the_upgrade() -> TestResult {
        let chosen = FramePreferences {
            foreground: 144,
            background: 30,
            show_fps: true,
            show_latency: false,
        };
        assert_eq!(version_2(chosen)?.render_performance(), chosen.into());
        Ok(())
    }

    /// The upgrade runs once, so readouts that are turned off again stay off.
    #[test]
    fn readouts_turned_off_after_the_upgrade_stay_off() -> TestResult {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let mut settings = SettingsState::new(Some(path.clone()));
        let mut chosen = settings.preferences.clone();
        chosen.toggle_fps_lag_indicator();
        settings.apply(chosen);
        let shown = SettingsState::new(Some(path))
            .preferences
            .render_performance();
        assert!(!shown.show_fps && !shown.show_latency);
        Ok(())
    }

    #[test]
    fn frame_limits_follow_focus_and_report_measured_frames_and_server_latency()
    -> Result<(), Box<dyn std::error::Error>> {
        let prefs = FramePreferences {
            foreground: 60,
            background: 10,
            show_fps: true,
            show_latency: true,
        };
        let mut clock = FramePacer::default();
        assert_eq!(clock.request(0, prefs, true), (true, 16_666_666));
        assert_eq!(clock.request(5_000_000, prefs, true), (false, 16_666_666));
        assert_eq!(
            clock.request(50_000_000, prefs, false),
            (false, 100_000_000)
        );
        assert_eq!(
            clock.request(100_000_000, prefs, false),
            (true, 200_000_000)
        );
        assert_eq!(clock.request(120_000_000, prefs, true), (true, 136_666_666));
        assert_eq!(clock.fps(), None);
        for frame in 0..=60 {
            clock.presented(frame * 1_000_000_000 / 60);
        }
        assert_eq!(clock.fps(), Some(60));
        assert_eq!(
            prefs.indicator(clock.fps(), Some(42)),
            "FPS: 60 · Latency: ~42 ms"
        );
        assert!(prefs.indicator(None, None).contains("Latency: unavailable"));
        let (link, _, outbox) = crate::play::play_channel();
        assert_eq!(link.performance_latency(), None);
        outbox.spell_bar_initialize(Some(oteryn_session::ActorCooldownUpdate {
            value: oteryn_session::ActorCooldowns {
                server_now_ms: 10,
                rtt_ms: Some(42),
                entries: vec![],
            },
            received_at: std::time::Instant::now(),
            snapshot: true,
        }));
        assert_eq!(link.performance_latency(), Some(42));
        let fixture = crate::play::screenshot::TestDir::new()?;
        let path = fixture.join("frame-preferences.json");
        let mut settings = SettingsState::new(Some(path.clone()));
        let mut updated = settings.preferences.clone();
        updated.frames = prefs;
        settings.apply(updated.clone());
        assert_eq!(
            SettingsState::new(Some(path.clone())).preferences.frames,
            prefs
        );
        for foreground in [0, 361, 500] {
            let frames = FramePreferences {
                foreground,
                ..prefs
            };
            assert!(frames.valid());
            assert!(super::super::PerformanceSettings::from(frames).valid());
        }
        updated.frames.foreground = 501;
        settings.apply(updated);
        assert_eq!(settings.preferences.frames, prefs);
        std::fs::remove_file(path)?;
        Ok(())
    }
}
