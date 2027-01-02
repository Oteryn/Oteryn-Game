//! A second start on one profile, while the first client runs: it ends with a clear message and
//! leaves the first client's lock and the player's saved files as they were. The test holds the
//! lock with the call that the first client makes, so no start opens a window or a connection.
#![cfg(all(target_os = "linux", feature = "bevy-shell"))]
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

type Error = Box<dyn std::error::Error>;

/// Tells the second run of this test that it plays the first client in the given home.
const FIRST: &str = "OTERYN_BATCH31_FIRST_CLIENT";
const NAME: &str = "a_second_start_ends_and_leaves_the_saved_options";

/// Every file below the home with its content.
fn files(directory: &Path, found: &mut BTreeMap<PathBuf, Vec<u8>>) -> Result<(), Error> {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            files(&path, found)?;
        } else {
            found.insert(path.clone(), std::fs::read(path)?);
        }
    }
    Ok(())
}

fn second_starts(home: &Path) -> Result<(), Error> {
    let _first = oteryn_client::linux_instance::acquire_client_instance()?;
    let saved = home.join(".config/Oteryn");
    std::fs::create_dir_all(&saved)?;
    // Not the defaults, and not a file that the client would write itself.
    std::fs::write(saved.join("client-preferences.json"), b"{ \"saved\": 1 }")?;
    std::fs::write(saved.join("native-login.json"), b"{ \"login\": 2 }")?;
    let mut before = BTreeMap::new();
    files(home, &mut before)?;
    assert_eq!(before.len(), 3, "{before:?}");
    for (name, executable) in [
        ("oteryn-client", env!("CARGO_BIN_EXE_oteryn-client")),
        (
            "oteryn-client-bevy",
            env!("CARGO_BIN_EXE_oteryn-client-bevy"),
        ),
    ] {
        // Twice: the refused start must not have freed the lock for the next one.
        for start in ["second", "third"] {
            let output = Command::new(executable).output()?;
            let error = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(3), "{name}, {start}: {error}");
            assert!(
                error.contains("Oteryn is already running."),
                "{name}, {start}: {error}"
            );
            let mut after = BTreeMap::new();
            files(home, &mut after)?;
            assert_eq!(after, before, "{name}, {start}");
        }
    }
    Ok(())
}

#[test]
fn a_second_start_ends_and_leaves_the_saved_options() -> Result<(), Error> {
    if let Some(home) = std::env::var_os(FIRST) {
        return second_starts(Path::new(&home));
    }
    let home = tempfile::tempdir()?;
    let status = Command::new(std::env::current_exe()?)
        .args(["--exact", NAME, "--nocapture"])
        .env(FIRST, home.path())
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join(".config"))
        .env("LANG", "C")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("XDG_RUNTIME_DIR")
        .status()?;
    assert!(status.success(), "the run with the first client: {status}");
    Ok(())
}
