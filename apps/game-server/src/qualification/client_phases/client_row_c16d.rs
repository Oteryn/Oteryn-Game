//! Live C16d admission capture and client replay.

use super::*;
use std::io::Write;

const REPLAY_TEST: &str = "play::e2e_c16d::e2e_c16d_native_drag_cast_and_render";

pub(super) async fn run_packet(clients: &SeamClients<'_>, _world: &BundleWorld) {
    run(clients, "C16d.client", "NODE_BOOT_C16D_ACCOUNT").await;
}

pub(super) async fn run_full(clients: &SeamClients<'_>) {
    run(clients, "C16d.full", "NODE_BOOT_C16D_FULL_ACCOUNT").await;
}

async fn run(clients: &SeamClients<'_>, scenario: &'static str, account_env: &str) {
    match verdict::observe(capture_and_replay(clients, scenario, account_env)).await {
        Ok(()) => evidence(&format!(
            "e2e_all scenario={scenario} status=PASS evidence=live-rune-effects-relog-and-client-replay"
        )),
        Err(error) => evidence(&format!(
            "e2e_all scenario={scenario} status=FAIL evidence={error}"
        )),
    }
}

async fn capture_and_replay(
    clients: &SeamClients<'_>,
    scenario: &'static str,
    account_env: &str,
) -> TestResult {
    let directory = fresh_capture_directory()?;
    evidence(&format!("{scenario} capture={}", directory.display()));

    use sha2::{Digest, Sha256};
    let files = full_e2ef5::tile_item_client_capture(clients, scenario, account_env).await?;
    for (name, bytes) in &files {
        if bytes.is_empty() {
            return Err(format!("C16d empty live capture {name}").into());
        }
        std::fs::File::create_new(directory.join(name))?.write_all(bytes)?;
    }

    let capture_digests = files.iter()
        .map(|(name, bytes)| format!("{name} {:02x?}", Sha256::digest(bytes).as_slice()))
        .collect::<Vec<_>>()
        .join("\n");
    let replay = tokio::task::spawn_blocking({
        let directory = directory.clone();
        move || {
            std::process::Command::new("timeout")
                .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
                .env("E2E_ALL_CAPTURE_DIR", directory)
                .env("C16D_CAPTURE_DIGESTS", capture_digests)
                .env("OTERYN_ASSET_DIR", std::env::var_os("OTERYN_ASSET_DIR").unwrap_or_else(|| {
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").into_os_string()
                }))
                .args([
                    "1800s",
                    env!("CARGO"),
                    "test",
                    "--locked",
                    "-p",
                    "oteryn-client",
                    "--lib",
                    REPLAY_TEST,
                    "--",
                    "--ignored",
                    "--exact",
                    "--format",
                    "pretty",
                ])
                .output()
        }
    })
    .await??;

    let log = directory.join("replay.log");
    let mut writer = std::fs::File::create_new(&log)?;
    writer.write_all(&replay.stdout)?;
    writer.write_all(&replay.stderr)?;
    let stdout = String::from_utf8_lossy(&replay.stdout);
    let passed = format!("test {REPLAY_TEST} ... ok");
    if !replay.status.success()
        || stdout.lines().filter(|line| *line == passed).count() != 1
        || !stdout.lines().any(|line| line == "running 1 test")
        || !stdout.lines().any(|line| {
            line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;")
        })
    {
        return Err(format!(
            "C16d replay failed: {} log={}",
            replay.status,
            log.display()
        )
        .into());
    }
    for (name, bytes) in files {
        if std::fs::read(directory.join(name))? != bytes {
            return Err(format!("C16d live capture changed during replay: {name}").into());
        }
    }
    evidence(&format!(
        "{scenario} replay={REPLAY_TEST} tests_passed=1 log={} status=PASS",
        log.display()
    ));
    Ok(())
}

fn fresh_capture_directory() -> TestResult<std::path::PathBuf> {
    let parent = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    let parent = parent.canonicalize()?;
    let output = std::process::Command::new("mktemp")
        .arg("-d")
        .arg(parent.join("oteryn-c16d-capture.XXXXXXXXXX"))
        .output()?;
    if !output.status.success() {
        return Err(format!("C16d capture directory creation failed: {}", output.status).into());
    }
    Ok(std::str::from_utf8(&output.stdout)?.trim_end().into())
}
