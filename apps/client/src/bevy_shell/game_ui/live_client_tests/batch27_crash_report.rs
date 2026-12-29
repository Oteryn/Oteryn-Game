//! A report of a crash: stored by the dying client, shown to the player after the restart and
//! delivered in the game only with his consent. The dialog that asks him is a Windows message
//! box, so his answer is given here to the review that the dialog feeds.
use super::batch17_script::{Answer, Played, fault};
use crate::{
    bevy_shell::click_harness::{SIZES, TestResult, scenario},
    crash_report::{install_hook, review_pending_at},
    native_login::settings_path,
};
use bevy::input_focus::InputFocus;
use oteryn_client_runtime::support_intake::{
    CAPABILITY_SUPPORT_INTAKE_V1, CRASH, decode_submission,
};
use oteryn_session::test_support::wire::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT;
use std::{
    path::Path,
    process::{Command, Output},
    time::{Duration, Instant},
};

/// Says what the process does; the reports lie in the user's settings folder, which only the
/// environment of a process can move.
const PART: &str = "OTERYN_TEST_CRASH_REPORT";
const PRIVATE: &str = "the player's private words";

/// Runs this test again as a client process of the player with this folder.
fn client_process(part: &str, folder: &Path) -> TestResult<Output> {
    let name = std::thread::current().name().ok_or("test name")?.to_owned();
    let mut child = Command::new(std::env::current_exe()?);
    for variable in ["XDG_CONFIG_HOME", "HOME", "LOCALAPPDATA"] {
        child.env(variable, folder);
    }
    Ok(child
        .args(["--exact", &name, "--nocapture"])
        .env(PART, part)
        .output()?)
}

/// Enters the game on a server that gives this answer to a crash report, as
/// `support_intake_wire` of the dispatch does.
fn enter(delivered: bool) -> TestResult<Played> {
    Played::new(
        SIZES[0],
        &[6, CAPABILITY_SUPPORT_INTAKE_V1],
        &[],
        move |kind, _| {
            Ok(if kind == CRASH && delivered {
                Answer::accept(vec![1])
            } else {
                Answer::reject(Vec::new())
            })
        },
    )
}

/// Walks until the server has a step. The client sends what it queued at the start before that.
fn walk(played: &mut Played) -> TestResult {
    let end = Instant::now() + Duration::from_secs(10);
    while played
        .unread(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT)
        .is_empty()
    {
        if Instant::now() >= end {
            return Err("no step reached the server".into());
        }
        let world = played.client.app.world_mut();
        world.resource_mut::<InputFocus>().clear();
        played.client.press_chord("ArrowUp")?;
        played.client.app.update();
        std::thread::yield_now();
    }
    Ok(())
}

fn enter_without_report() -> TestResult {
    let mut played = enter(true)?;
    walk(&mut played)?;
    assert!(played.unread(CRASH).is_empty(), "a report was sent");
    Ok(())
}

fn restarted() -> TestResult {
    let pending = settings_path()?.with_file_name("pending-crash.txt");
    let approved = pending.with_file_name("approved-crash.txt");
    let stored = std::fs::read(&pending)?;

    // Not asked yet, then refused by the player.
    enter_without_report()?;
    assert!(pending.exists(), "the report waits for the question");
    assert!(!review_pending_at(&pending, &approved, |_| false)?);
    assert!(!pending.exists() && !approved.exists());
    enter_without_report()?;

    // The next crash: the player reads the report and agrees.
    std::fs::write(&pending, stored)?;
    let mut shown = String::new();
    assert!(review_pending_at(&pending, &approved, |preview| {
        preview.clone_into(&mut shown);
        true
    })?);
    assert!(shown.contains("batch27_crash_report.rs:"), "{shown}");
    assert!(!shown.contains(PRIVATE), "{shown}");
    assert!(!pending.exists());

    let mut played = enter(false)?;
    let sent = played.sent(CRASH)?;
    assert_eq!(decode_submission(&sent).map_err(fault)?, shown);
    played.texts("the refusal", |texts| {
        texts
            .iter()
            .any(|text| text.contains("Crash report was refused by the server. Saved for retry."))
    })?;
    assert_eq!(std::fs::read_to_string(&approved)?, shown);
    walk(&mut played)?;
    assert!(played.unread(CRASH).is_empty(), "sent twice in one session");
    drop(played);

    let mut played = enter(true)?;
    assert_eq!(played.sent(CRASH)?, sent, "the retry is the same report");
    played.texts("the delivery", |texts| {
        texts
            .iter()
            .any(|text| text.contains("Crash report delivered."))
    })?;
    assert!(!approved.exists(), "the delivered report is kept");
    drop(played);
    enter_without_report()
}

#[test]
#[allow(clippy::panic)] // The child process crashes on purpose to leave a crash report.
fn a_crash_report_is_sent_only_with_consent_and_kept_until_it_is_delivered() -> TestResult {
    match std::env::var(PART).as_deref() {
        Ok("crash") => {
            install_hook();
            std::panic::panic_any(PRIVATE)
        }
        Ok(_) => scenario(restarted),
        Err(_) => {
            let folder = tempfile::tempdir()?;
            let crash = client_process("crash", folder.path())?;
            assert!(!crash.status.success(), "the client did not crash");
            let start = client_process("start", folder.path())?;
            let text = String::from_utf8_lossy(&start.stdout);
            if start.status.success() && text.contains("1 passed") {
                return Ok(());
            }
            let errors = String::from_utf8_lossy(&start.stderr);
            Err(format!("{text}{errors}").into())
        }
    }
}
