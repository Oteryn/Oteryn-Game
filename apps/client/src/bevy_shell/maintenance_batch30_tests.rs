//! The player checks, verifies and repairs a damaged installation with the mouse. Only the
//! download is left out: the package of the release is on the disk already.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, TestResult, player_keys::button_captioned, scenario},
    updater::{
        batch30_local_release::{CLIENT, FILES, RELEASE, THEME, installed, run},
        read_release_pointer,
    },
};
use std::fs;

const VERIFY: &str = "Verify installed files";
const REPAIR: &str = "Download and repair from the signed release";

fn start_local(directory: PathBuf, _channel: &str, action: Action) -> Receiver<Outcome> {
    let (tx, rx) = mpsc::channel();
    // A failed spawn drops the sender; the window then reports a stopped operation.
    let _ = std::thread::Builder::new().spawn(move || {
        let _ = tx.send(run(&directory, action));
    });
    rx
}

/// Opens the window as `maintenance::run` does, with a check of the release under way.
fn open(directory: &Path) -> TestResult<Client> {
    let state = Maintenance {
        directory: directory.to_path_buf(),
        channel: "beta".into(),
        stage: Stage::Working,
        pending: Some((
            Action::Check,
            start_local(directory.to_path_buf(), "beta", Action::Check),
        )),
        report: String::new(),
        outcome: Arc::new(Mutex::new(None)),
        start: start_local,
    };
    // The size `run_window` gives the window.
    let mut client = Client::standalone([560, 320], |app| install(app, state))?;
    reads(&mut client, "Installed: ")?;
    Ok(client)
}

fn reads(client: &mut Client, part: &str) -> TestResult {
    client.wait(part, |app| {
        report(app).is_ok_and(|report| report.contains(part))
    })
}

fn press(client: &mut Client, caption: &str) -> TestResult {
    client.click(caption, |app| button_captioned(app, caption))
}

#[test]
fn a_damaged_file_is_found_and_repaired_without_touching_the_client_in_use() -> TestResult {
    scenario(|| {
        for damaged in [CLIENT, THEME] {
            let fixture = crate::play::screenshot::TestDir::new()?;
            let directory = fixture.path();
            installed(directory)?;
            let old = directory.join("releases").join(RELEASE);
            // As long as the right file, so only its bytes tell.
            let mut bytes = fs::read(old.join(damaged))?;
            bytes[0] ^= 1;
            fs::write(old.join(damaged), &bytes)?;

            let mut client = open(directory)?;
            assert!(button_captioned(&mut client.app, REPAIR).is_none());
            // Only the left button presses a choice.
            client.player_right_click(VERIFY, |app| button_captioned(app, VERIFY))?;
            assert!(report(&mut client.app)?.contains("Installed: "));
            press(&mut client, VERIFY)?;
            reads(&mut client, "Verification failed.")?;
            assert_eq!(read_release_pointer(directory)?.trim(), RELEASE);
            press(&mut client, REPAIR)?;
            let repaired = format!("{RELEASE}~1");
            reads(&mut client, &repaired)?;

            // The next start uses whole files; the ones a running client has open stay.
            assert_eq!(read_release_pointer(directory)?.trim(), repaired);
            for (name, signed) in FILES {
                assert_eq!(
                    fs::read(directory.join("releases").join(&repaired).join(name))?,
                    signed,
                    "{name}"
                );
                let kept = if name == damaged { &bytes[..] } else { signed };
                assert_eq!(fs::read(old.join(name))?, kept, "{name}");
            }
            press(&mut client, "Close")?;
            client.wait("the end of the window", |app| app.should_exit().is_some())?;

            let mut client = open(directory)?;
            press(&mut client, VERIFY)?;
            reads(&mut client, "The installed files are whole.")?;
            assert!(button_captioned(&mut client.app, REPAIR).is_none());
        }
        Ok(())
    })
}

#[test]
fn a_pointer_that_the_launcher_refuses_is_offered_for_repair() -> TestResult {
    scenario(|| {
        let fixture = crate::play::screenshot::TestDir::new()?;
        let directory = fixture.path();
        installed(directory)?;
        let pointer = directory.join("current.txt");
        fs::write(&pointer, format!(" {RELEASE}\n"))?;
        let mut client = open(directory)?;
        press(&mut client, VERIFY)?;
        reads(&mut client, "Verification failed.")?;
        press(&mut client, REPAIR)?;
        reads(&mut client, &format!("{RELEASE}~1"))?;
        let repaired = read_release_pointer(directory)?;
        assert_eq!(
            crate::updater::active_release(&repaired),
            Some(format!("{RELEASE}~1").as_str())
        );
        Ok(())
    })
}
