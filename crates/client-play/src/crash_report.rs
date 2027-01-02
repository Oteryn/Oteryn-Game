//! Local crash evidence.
//!
//! A panic writes `crashes/crash-<UTC timestamp>.log` in the client user-data directory: the
//! panic message and location, a backtrace, the build, OS and graphics adapter, the lifecycle
//! state and the last 200 log lines. Every text passes [`redact`] before it is written. These
//! files and the rolling `logs/` files stay on this computer: nothing here uploads or exports
//! them, and nothing leaves the computer without the consent dialog below. The consent-gated
//! delivery report (`pending-crash.txt`) still carries only the build, OS and source location:
//! no panic text, account data, memory or environment values.
use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
};

mod local_log;
mod redaction;
pub use local_log::{
    CRASH_DIRECTORY, CrashContext, LOG_DIRECTORY, LineLevel, LogCounters, RECENT_LINES, Utc,
    log_counters, recent_log_lines, record_log_line, set_crash_context, take_unseen_crash,
    user_data_directory,
};
pub use redaction::redact;

const STARTUP_LOG: &str = "startup.log";
const LAUNCHER_EXIT_CODE: &str = "launcher-exit-code.txt";

fn user_data_file(name: &str) -> Option<PathBuf> {
    crate::native_login::settings_path()
        .ok()?
        .parent()
        .map(|directory| directory.join(name))
}

fn append_startup_at(path: &Path, component: &str, detail: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{component}: {detail}")
}

/// Retain a secret-free startup failure for a window-subsystem process whose stderr is hidden.
pub fn record_startup_failure(component: &str, detail: &str) {
    if let Some(path) = user_data_file(STARTUP_LOG) {
        let _ = append_startup_at(&path, component, detail);
    }
}

/// Publish the launcher's own result so unattended installer diagnostics can distinguish spawn
/// failure from a client that started and exited.
pub fn record_launcher_exit_code(code: u8) {
    let Some(path) = user_data_file(LAUNCHER_EXIT_CODE) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, format!("{code}\n"));
}

pub struct CrashReport {
    source: String,
    line: u32,
}
impl CrashReport {
    pub fn capture(source: Option<&str>, line: u32) -> Self {
        let name = source
            .unwrap_or("unknown")
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("unknown");
        Self {
            source: name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
                .take(120)
                .collect(),
            line,
        }
    }
    pub fn preview(&self) -> String {
        lfmt!(
            "Oteryn crash report\nBuild: {}\nOS: {}\nArchitecture: {}\nSource: {}:{}\nNo panic text, account data, memory or environment values collected.\n",
            crate::CLIENT_BUILD,
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.source,
            self.line
        )
    }
    pub fn save(&self, path: &Path, consent: bool) -> io::Result<bool> {
        save(&self.preview(), path, consent)
    }
}
pub fn save(preview: &str, path: &Path, consent: bool) -> io::Result<bool> {
    if !consent {
        return Ok(false);
    }
    // A report cut short by a full disk must not block the next attempt or be delivered.
    crate::atomic_file::publish_new(path, preview.as_bytes())?;
    Ok(true)
}
fn pending_path() -> Option<PathBuf> {
    crate::native_login::settings_path()
        .ok()?
        .parent()
        .map(|p| p.join("pending-crash.txt"))
}
/// Install once at process startup: write the local crash log, and retain the first crash
/// report until the user reviews it.
pub fn install_hook() {
    let previous = std::panic::take_hook();
    let crashes = local_log::user_data_directory().map(|base| base.join(CRASH_DIRECTORY));
    std::panic::set_hook(Box::new(move |info| {
        if let Some(directory) = &crashes
            && let Ok(path) = local_log::record_panic(directory, info)
        {
            let _ = writeln!(io::stderr(), "Oteryn crash log saved at {}", path.display());
        }
        if let Some(path) = pending_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let location = info.location();
            let report =
                CrashReport::capture(location.map(|l| l.file()), location.map_or(0, |l| l.line()));
            let _ = report.save(&path, true);
        }
        previous(info);
    }));
}
/// Review retained evidence, removing it only after declining or durably saving approved text.
/// The native login caller supplies its synchronous consent dialog.
pub fn review_pending_at(
    pending: &Path,
    destination: &Path,
    consent: impl FnOnce(&str) -> bool,
) -> io::Result<bool> {
    use std::io::Read;
    let file = std::fs::File::open(pending)?;
    let mut preview = String::new();
    file.take(4097).read_to_string(&mut preview)?;
    if preview.len() > 4096 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Crash report is too large",
        ));
    }
    let preview = crate::support_delivery::preview(&preview);
    if preview.len() > 4096 {
        return Err(io::Error::other("Crash report is too large"));
    }
    let approved = consent(&preview);
    if approved {
        crate::support_delivery::approved_file(|| save(&preview, destination, true))?;
    }
    std::fs::remove_file(pending)?;
    Ok(approved)
}
/// Preview and delivery consent run on the UI thread after a previous crash.
#[cfg(windows)]
pub fn review_pending() {
    let Some(path) = pending_path() else { return };
    if !path.exists() {
        return;
    }
    let destination = path.with_file_name("approved-crash.txt");
    match review_pending_at(&path, &destination, |preview| {
        consent_dialog(&lfmt!(
            "{preview}\nSend exactly this report to the Oteryn game server on your next signed-in play session? Yes queues delivery; No discards it.",
            preview = preview
        ))
    }) {
        Ok(true) => crate::win_mutex::show_error(tr!(
            "Crash report queued for delivery on your next play session."
        )),
        Ok(false) => {}
        Err(_) => crate::win_mutex::show_error(
            "Cannot review or save the crash report. The pending report was retained.",
        ),
    }
}
#[cfg(windows)]
// This is the native consent dialog; pointers live for the synchronous call.
#[allow(unsafe_code)]
pub fn consent_dialog(message: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MessageBoxW,
    };
    let wide = |s: &str| {
        s.replace('\0', "\u{fffd}")
            .encode_utf16()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(message).as_ptr(),
            wide(tr!("Oteryn — local report consent")).as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::{append_startup_at, review_pending_at, save};

    #[test]
    fn a_report_that_could_not_be_saved_leaves_no_file_and_is_saved_next_time()
    -> std::io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let pending = fixture.path().join("pending-crash.txt");
        let approved = fixture.path().join("approved-crash.txt");
        save("Oteryn crash report\nBuild: 1\n", &pending, true)?;
        crate::atomic_file::fail_durable_rename_to(&approved);
        assert!(review_pending_at(&pending, &approved, |_| true).is_err());
        assert!(!approved.exists());
        assert_eq!(std::fs::read_dir(fixture.path())?.count(), 1);
        assert!(review_pending_at(&pending, &approved, |_| true)?);
        let saved = std::fs::read_to_string(&approved)?;
        assert!(saved.contains("Build: 1"));
        assert!(save("a second report", &approved, true).is_err());
        assert_eq!(std::fs::read_to_string(&approved)?, saved);
        Ok(())
    }

    #[test]
    fn startup_failures_are_appended_for_later_diagnosis() -> std::io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let directory = fixture.path().join("oteryn-startup-log");
        let path = directory.join("nested").join("startup.log");
        append_startup_at(&path, "launcher", "spawn failed")?;
        append_startup_at(&path, "client", "window creation failed")?;
        assert_eq!(
            std::fs::read_to_string(&path)?,
            "launcher: spawn failed\nclient: window creation failed\n"
        );
        std::fs::remove_dir_all(directory)
    }
}
