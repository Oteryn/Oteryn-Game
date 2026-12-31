//! Screenshot requests share the settings caller on every platform; native capture supplies pixels.
use super::{PreferenceStore, SettingsState};
#[path = "boss_capture.rs"]
mod boss_capture;
pub(in crate::play) use boss_capture::BossCapture;
#[path = "screenshot_backlog.rs"]
mod backlog;
pub(super) use backlog::ScreenshotRuntime;
#[cfg(bevy_shell)]
pub use backlog::{CaptureAction, ScreenshotBatch, SituationCapture};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub use super::ScreenshotPreferences;

pub struct Pixels {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}
impl Pixels {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> io::Result<Self> {
        if width == 0
            || height == 0
            || width > 16384
            || height > 16384
            || u64::from(width) * u64::from(height) > 32 * 1024 * 1024
            || rgba.len() != width as usize * height as usize * 4
        {
            return Err(io::Error::other(tr!("Invalid screenshot dimensions")));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn save(&self, folder: &str) -> io::Result<PathBuf> {
        self.save_to(&screenshot_directory(Path::new(folder))?, "")
    }

    /// `label` is the character and the event, as `onScreenShot` of OTClient's
    /// `controllers/screenshot.lua` names a picture.
    fn save_to(&self, folder: &Path, label: &str) -> io::Result<PathBuf> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        let label: String = label
            .chars()
            .filter(|&c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-' | '\''))
            .collect();
        let label = if label.is_empty() {
            "oteryn"
        } else {
            label.as_str()
        };
        let stamp = file_stamp(seconds);
        let (path, file) = retry_capture_name(|| {
            let path = folder.join(format!(
                "{label}_{stamp}-{}-{}.bmp",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            let file = create_capture_file(&path)?;
            Ok((path, file))
        })?;
        let mut file = BufWriter::new(file);
        let result = self
            .write_bmp(&mut file)
            .and_then(|()| file.flush())
            .and_then(|()| file.get_ref().sync_all());
        if let Err(error) = result {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        Ok(path)
    }

    fn write_bmp(&self, file: &mut impl Write) -> io::Result<()> {
        let stride = (self.width * 3).div_ceil(4) * 4;
        let size = stride * self.height;
        file.write_all(b"BM")?;
        file.write_all(&(54 + size).to_le_bytes())?;
        file.write_all(&[0; 4])?;
        file.write_all(&54_u32.to_le_bytes())?;
        file.write_all(&40_u32.to_le_bytes())?;
        file.write_all(&self.width.to_le_bytes())?;
        file.write_all(&self.height.to_le_bytes())?;
        file.write_all(&1_u16.to_le_bytes())?;
        file.write_all(&24_u16.to_le_bytes())?;
        file.write_all(&0_u32.to_le_bytes())?;
        file.write_all(&size.to_le_bytes())?;
        file.write_all(&[0; 16])?;
        for row in self.rgba.chunks_exact(self.width as usize * 4).rev() {
            for pixel in row.as_chunks::<4>().0 {
                file.write_all(&[pixel[2], pixel[1], pixel[0]])?;
            }
            file.write_all(&[0; 3][..(stride - self.width * 3) as usize])?;
        }
        Ok(())
    }
}

/// Year, month, day, hour, minute and second in UTC, so that the names sort by time.
fn file_stamp(seconds: u64) -> String {
    // Howard Hinnant's civil_from_days for days since 1970.
    let days = seconds / 86_400 + 719_468;
    let era_day = days % 146_097;
    let era_year = (era_day - era_day / 1_460 + era_day / 36_524 - era_day / 146_096) / 365;
    let year_day = era_day - (365 * era_year + era_year / 4 - era_year / 100);
    let shifted = (5 * year_day + 2) / 153;
    let day = year_day - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = days / 146_097 * 400 + era_year + u64::from(month <= 2);
    let (hour, minute, second) = (seconds / 3_600 % 24, seconds / 60 % 60, seconds % 60);
    format!("{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}")
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn a_file_name_tells_the_date_and_the_time() {
    assert_eq!(file_stamp(0), "19700101000000");
    assert_eq!(file_stamp(951_827_696), "20000229123456");
    assert_eq!(file_stamp(1_767_225_599), "20251231235959");
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CaptureObservations {
    tracked_loot: u64,
    pub(in crate::play) tracker: [u64; 3],
    pub(in crate::play) personal_boss_events: bool,
    boss_revision: u64,
    pending_boss_defeats: u64,
    credited_kills: u64,
    kill_feed: bool,
    low_health: u64,
    gift_of_life: u64,
    pub(in crate::play) confirmed_death: Option<(u64, bool)>,
    was_low: Option<bool>,
}
impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn observe_capture_event(&mut self, event: &oteryn_session::SessionEvent) {
        use crate::play::feature_local_death_respawn::protocol::event_actor_vitals;
        use oteryn_session::{SessionEvent, analyser_transport::AnalyserFact};
        let mut observe = |fact: &AnalyserFact| {
            #[cfg(bevy_shell)]
            if let AnalyserFact::KillLoot {
                corpse_items, gold, ..
            } = fact
            {
                self.screen_loot.record(corpse_items, *gold);
            }
            if matches!(fact, AnalyserFact::Kill { .. }) {
                self.capture_observations.credited_kills =
                    self.capture_observations.credited_kills.wrapping_add(1);
            }
        };
        match event {
            SessionEvent::ServerMessage(delta)
                if matches!(delta.value, oteryn_session::ServerMessage::BossDefeated(_)) =>
            {
                let observed = &mut self.capture_observations;
                if oteryn_client_ui::boss_defeated::advanced(
                    delta.new_revision,
                    observed.boss_revision,
                ) {
                    observed.boss_revision = delta.new_revision;
                    observed.pending_boss_defeats = observed.pending_boss_defeats.saturating_add(1);
                }
            }
            SessionEvent::AnalyserFacts(delta) => delta.value.iter().for_each(&mut observe),
            SessionEvent::AnalyserAttributedFacts(delta) => {
                delta.value.iter().for_each(|row| observe(&row.fact))
            }
            _ => {}
        }
        if matches!(event, SessionEvent::GiftOfLife { .. }) {
            self.capture_observations.gift_of_life =
                self.capture_observations.gift_of_life.wrapping_add(1);
        }
        if let Some(vitals) = event_actor_vitals(event)
            && vitals.max_health > 0
        {
            let low = vitals.health > 0
                && u64::from(vitals.health) * 100 <= u64::from(vitals.max_health) * 4;
            if self.capture_observations.was_low == Some(false) && low {
                self.capture_observations.low_health =
                    self.capture_observations.low_health.wrapping_add(1);
            }
            self.capture_observations.was_low = (vitals.health > 0).then_some(low);
        }
    }
}
impl crate::play::PlayLink {
    fn take_boss_defeat(&self, enabled: bool, capture_pending: bool) -> bool {
        let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
        let count = &mut mailbox.capture_observations.pending_boss_defeats;
        if !enabled {
            *count = 0;
        }
        if *count == 0 || capture_pending {
            return false;
        }
        *count -= 1;
        true
    }

    fn capture_observations(&self) -> CaptureObservations {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        CaptureObservations {
            tracked_loot: mailbox.analyser.tracked_loot_receipts,
            kill_feed: mailbox.analyser.selected,
            ..mailbox.capture_observations
        }
    }
}
pub fn screenshot_directory(folder: &Path) -> io::Result<PathBuf> {
    if !folder.as_os_str().is_empty() {
        if !folder.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose an absolute screenshot folder",
            ));
        }
        return Ok(folder.to_path_buf());
    }
    if let Some(path) = PreferenceStore::path().filter(|path| path.is_absolute()) {
        return Ok(path.with_file_name("screenshots"));
    }
    #[cfg(unix)]
    {
        private_capture_directory()
    }
    #[cfg(not(unix))]
    {
        Ok(local_app_data()
            .unwrap_or_else(std::env::temp_dir)
            .join("Oteryn/screenshots"))
    }
}

#[cfg(not(unix))]
fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

pub fn retry_capture_name<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    const MAX_ATTEMPTS: usize = 32;
    for _ in 1..MAX_ATTEMPTS {
        match attempt() {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            result => return result,
        }
    }
    attempt()
}

#[cfg(windows)]
#[path = "screenshot_windows.rs"]
mod windows;

/// Newly created screenshot directories have the same privacy whether opened or saved into.
#[cfg(windows)]
pub fn ensure_screenshot_directory(path: &Path) -> io::Result<()> {
    windows::create_private_directory(path)
}

#[cfg(not(windows))]
pub fn ensure_screenshot_directory(path: &Path) -> io::Result<()> {
    let mut directory = std::fs::DirBuilder::new();
    directory.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directory.mode(0o700);
    }
    directory.create(path).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            io::Error::new(io::ErrorKind::NotADirectory, error)
        } else {
            error
        }
    })
}

/// Open a new screenshot with private permissions before writing any pixels.
pub fn create_capture_file(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        ensure_screenshot_directory(parent)?;
    }
    options.open(path)
}

/// Keep the fallback private and reuse it for all captures in this process.
#[cfg(unix)]
fn private_capture_directory() -> io::Result<PathBuf> {
    use std::{
        os::unix::fs::DirBuilderExt,
        sync::Mutex,
        time::{SystemTime, UNIX_EPOCH},
    };
    static DIRECTORY: Mutex<Option<PathBuf>> = Mutex::new(None);
    let mut directory = DIRECTORY
        .lock()
        .map_err(|_| io::Error::other("Screenshot directory lock poisoned"))?;
    if let Some(path) = directory.as_ref() {
        return Ok(path.clone());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let folder =
        std::env::temp_dir().join(format!("oteryn-screenshots-{}-{stamp}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&folder)?;
    *directory = Some(folder.clone());
    Ok(folder)
}

pub trait CaptureSource {
    fn capture(&mut self, game_only: bool) -> io::Result<Pixels>;
}

impl SettingsState {
    #[cfg(bevy_shell)]
    pub fn manual_capture_requested(&self) -> bool {
        self.screenshot_requested
    }

    pub fn request_screenshot(&mut self) {
        self.screenshot_requested = true;
    }

    pub fn take_screenshot(
        &mut self,
        source: &mut impl CaptureSource,
    ) -> io::Result<Option<PathBuf>> {
        if !std::mem::take(&mut self.screenshot_requested) {
            return Ok(None);
        }
        let preferences = self.preferences.screenshots.effective();
        source
            .capture(preferences.game_only)?
            .save(&preferences.directory)
            .map(Some)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "screenshot_fixture.rs"]
mod fixture;
#[cfg(all(any(test, feature = "test-support"), bevy_shell, unix))]
pub use fixture::one_test_passed;
#[cfg(any(test, feature = "test-support"))]
pub use fixture::{TestDir, assert_one_test_passed, with_relative_capture_path};
