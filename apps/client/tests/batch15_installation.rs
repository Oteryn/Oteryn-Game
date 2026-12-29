//! A damaged installation: the player's start of the client stops with a clear error.
//! The instance lock of the test's home directory is taken, so a start that passes the
//! check ends as "already running" and never opens a window or a connection.
#![cfg(all(target_os = "linux", feature = "bevy-shell"))]
use std::{
    path::Path,
    process::{Command, Output},
};

type Error = Box<dyn std::error::Error>;

/// The release directory with one package whose content is `abc`.
fn installed() -> Result<tempfile::TempDir, Error> {
    let directory = tempfile::tempdir()?;
    let identity = oteryn_client::package_integrity::Identity::compiled();
    let manifest = serde_json::json!({
        "schema": "oteryn.client.packages.v1",
        "release": {
            "release_id": identity.release_id,
            "client_version": identity.client_version,
            "channel": identity.channel,
            "game_commit": identity.game_commit,
            "target": identity.target,
        },
        "packages": [{
            "id": "scene",
            "version": "1.2.3",
            "path": "packages/scene.bin",
            "size": 3,
            "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "provenance": {
                "source": "oteryn-generated",
                "source_ref": "Game test fixture generator",
            },
        }],
    });
    std::fs::create_dir_all(directory.path().join("packages"))?;
    std::fs::write(directory.path().join("packages/scene.bin"), b"abc")?;
    std::fs::write(
        directory.path().join("packages.json"),
        serde_json::to_vec(&manifest)?,
    )?;
    Ok(directory)
}

/// Starts the installed client as the player does: without an argument.
fn start(home: &Path, executable: &Path) -> std::io::Result<Output> {
    Command::new(executable)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("XDG_RUNTIME_DIR")
        .env("HOME", home)
        .output()
}

#[test]
fn a_start_with_a_corrupt_package_ends_with_a_clear_error() -> Result<(), Error> {
    let directory = installed()?;
    let home = directory.path();
    let state = home.join(".local/state/oteryn");
    std::fs::create_dir_all(&state)?;
    let guard = std::fs::File::create(state.join("oteryn-client.lock"))?;
    fs2::FileExt::try_lock_exclusive(&guard)?;
    for (name, source) in [
        ("oteryn-client", env!("CARGO_BIN_EXE_oteryn-client")),
        (
            "oteryn-client-bevy",
            env!("CARGO_BIN_EXE_oteryn-client-bevy"),
        ),
    ] {
        let executable = home.join(name);
        // A hard link avoids a writable executable; another volume needs the copy.
        std::fs::hard_link(source, &executable)
            .or_else(|_| std::fs::copy(source, &executable).map(|_| ()))?;

        std::fs::write(home.join("packages/scene.bin"), b"abc")?;
        let whole = start(home, &executable)?;
        let error = String::from_utf8_lossy(&whole.stderr);
        assert_eq!(whole.status.code(), Some(3), "{name}: {error}");
        assert!(error.contains("already running"), "{name}: {error}");

        std::fs::write(home.join("packages/scene.bin"), b"abd")?;
        let corrupt = start(home, &executable)?;
        let error = String::from_utf8_lossy(&corrupt.stderr);
        assert_eq!(corrupt.status.code(), Some(1), "{name}: {error}");
        assert!(
            error.contains("installation check failed") && error.contains("integrity mismatch"),
            "{name}: {error}"
        );
    }
    Ok(())
}
