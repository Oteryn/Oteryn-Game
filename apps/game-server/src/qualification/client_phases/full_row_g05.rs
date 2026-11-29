//! G05 delegates local settings persistence to the native client's app-level test.
use super::*;
use oteryn_dev_client::client_ui::reference_preferences;
use std::path::PathBuf;

const SETTINGS_TEST: &str = concat!(
    "play::feature_local_reference_preferences::settings::sync::e2e_n05::",
    "e2e_n05_settings_export_import_backup_defaults_and_corrupt_file",
);

const DESKTOP_TRANSFER: &str = "bevy_shell::game_ui::options::transfer::tests::captures_live_settings_export";
const DESKTOP_REPLAY: &str =
    "bevy_shell::game_ui::options::transfer::tests::replays_live_settings_export_after_readmission";
const DESKTOP_SHORTCUT: &str =
    "bevy_shell::owner::tests::ctrl_k_opens_the_hotkey_options_only_outside_blocked_input";
const TEST_TIMEOUT_SECONDS: u64 = 900;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::observe(client_settings(clients)).await;
    if let Err(error) = &result {
        let detail = error
            .to_string()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-");
        evidence(&format!(
            "e2e_all scenario=G05.client status=FAIL seconds={:.3} evidence={detail}",
            started.elapsed().as_secs_f64(),
        ));
    }
    let (status, detail) = match result {
        Ok(()) => ("PASS", "exact-settings-and-desktop-relog".to_owned()),
        Err(error) => (
            "FAIL",
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-"),
        ),
    };
    evidence(&format!(
        "e2e_all scenario=G05.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

async fn client_settings(clients: &SeamClients<'_>) -> TestResult {
    if reference_preferences::open_key(&[]) {
        return Err("step=open-key observed=fired-without-input".into());
    }
    evidence("G05_SETTINGS_SHORTCUT_CHECK PASS input=empty");

    run_client_test(SETTINGS_TEST, None).await?;
    run_client_test(DESKTOP_SHORTCUT, None).await?;

    let parent = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let output = std::process::Command::new("mktemp")
        .args(["-d", "oteryn-g05.XXXXXXXX"])
        .current_dir(&parent)
        .output()?;
    if !output.status.success() {
        return Err("G05 could not create private preferences directory".into());
    }
    let name = std::str::from_utf8(&output.stdout)?.trim();
    if !name.strip_prefix("oteryn-g05.").is_some_and(|suffix| {
        suffix.len() == 8 && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
    }) {
        return Err("G05 received an invalid private directory name".into());
    }
    let root = parent.join(name);
    let started = std::time::Instant::now();
    desktop_relog(clients, &root).await?;
    evidence(&format!(
        "e2e_all scenario=G05.client status=PASS seconds={:.3} evidence=capture:{}:replay:{}",
        started.elapsed().as_secs_f64(),
        root.join("export.json").display(),
        root.join("replay.log").display(),
    ));
    Ok(())
}

async fn desktop_relog(clients: &SeamClients<'_>, root: &Path) -> TestResult {
    let character = uuid_text(&clients.characters[1]).replace('-', "");
    let transfer_session = desktop_phase(clients, root, &character, "transfer", 0x75, None).await?;
    let capture = root.join("export.json");
    let exported = std::fs::read(&capture)?;
    if exported.is_empty() {
        return Err("G05 desktop export was empty".into());
    }
    evidence(&format!(
        "G05_CLIENT_CAPTURE path={} origin={transfer_session}",
        capture.display(),
    ));
    let result = desktop_phase(clients, root, &character, "reopen", 0x76, Some(transfer_session.clone())).await;
    let valid = match result {
        Ok(replay) if replay.split_once(':').map(|(session, _)| session)
            != transfer_session.split_once(':').map(|(session, _)| session)
            && std::fs::read(&capture)? == exported => {
            Ok(())
        }
        Ok(_) => Err("G05 replay reused a session or changed the capture".into()),
        Err(error) => Err(error),
    };
    valid
}

struct DesktopPhase {
    root: PathBuf,
    character: String,
    phase: &'static str,
    address: SocketAddr,
    world: String,
    channel: String,
    material: String,
    capture_origin: Option<String>,
}

async fn desktop_phase(
    clients: &SeamClients<'_>,
    root: &Path,
    character: &str,
    phase: &'static str,
    tag: u8,
    capture_origin: Option<String>,
) -> TestResult<String> {
    let material = row_admission_material(clients, tag, 1).await?;
    run_client_test(
        if phase == "reopen" {
            DESKTOP_REPLAY
        } else {
            DESKTOP_TRANSFER
        },
        Some(DesktopPhase {
            root: root.to_owned(),
            character: character.to_owned(),
            phase,
            address: clients.address,
            world: uuid_text(&clients.world),
            channel: uuid_text(&clients.channel),
            material,
            capture_origin: capture_origin.clone(),
        }),
    )
    .await?;
    let marker = std::fs::read_to_string(root.join(format!("verified-{phase}")))?;
    let origin = marker
        .strip_prefix(&format!("{phase}:{character}:"))
        .and_then(|line| line.strip_suffix('\n'))
        .ok_or("G05 live desktop marker mismatch")?;
    let (session, fingerprints) = origin
        .split_once(':')
        .ok_or("G05 desktop marker is missing capture provenance")?;
    let valid_digest = |digest: &str| {
        digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    if !fingerprints.split_once(':').is_some_and(|(export, active)| {
        valid_digest(export) && valid_digest(active)
    }) || capture_origin.as_deref().is_some_and(|source| {
        source.split_once(':').map(|(_, hashes)| hashes) != Some(fingerprints)
    }) {
        return Err("G05 capture fingerprints do not match".into());
    }
    if session.len() != 32 || !session.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid G05 session identity".into());
    }
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut session_id = [0; 16];
    for (index, byte) in session_id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&session[index * 2..index * 2 + 2], 16)?;
    }
    harness_support::assert_committed_logout_release(
        &mut database,
        &session_id,
        Some(&clients.characters[1]),
    )
    .await?;
    evidence(&format!(
        "G05_DESKTOP_PHASE_CHECK PASS phase={phase} character={character} session={session}"
    ));
    Ok(origin.to_owned())
}

async fn run_client_test(test: &'static str, relog: Option<DesktopPhase>) -> TestResult {
    // Cargo compilation has its own hard deadline. The watchdog resumes
    // after the bounded subprocess wait.
    verdict::Harness::global().bounded_wait(
        tokio::time::Instant::now() + Duration::from_secs(TEST_TIMEOUT_SECONDS + 10),
        "client-settings-subprocess",
    );
    let log_path = relog.as_ref().map(|phase| {
        phase.root.join(if phase.phase == "reopen" {
            "replay.log"
        } else {
            "transfer.log"
        })
    });
    let output = tokio::task::spawn_blocking(move || {
        let mut command = std::process::Command::new("timeout");
        command
            .args([
                "--kill-after=10s",
                &format!("{TEST_TIMEOUT_SECONDS}s"),
                "cargo",
                "+1.100.0",
                "test",
                "--locked",
                "-p",
                "oteryn-client",
                "--lib",
                "--features",
                "bevy-shell",
                "--jobs",
                "2",
                test,
                "--",
                "--exact",
                "--format",
                "pretty",
                "--show-output",
            ])
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        if let Some(phase) = relog {
            command
                .env("LOCALAPPDATA", &phase.root)
                .env("OTERYN_G05_SETTINGS_DIR", phase.root)
                .env("OTERYN_G05_CHARACTER", phase.character)
                .env("OTERYN_G05_PHASE", phase.phase)
                .env("OTERYN_G05_ADDRESS", phase.address.to_string())
                .env("OTERYN_G05_WORLD", phase.world)
                .env("OTERYN_G05_CHANNEL", phase.channel)
                .env("OTERYN_G05_ADMISSION_MATERIAL", phase.material);
            if let Some(origin) = phase.capture_origin {
                command.env("OTERYN_G05_CAPTURE_ORIGIN", origin);
            }
        }
        if matches!(test, DESKTOP_TRANSFER | DESKTOP_REPLAY) {
            command.arg("--ignored");
        }
        command.output()
    })
    .await??;
    if let Some(log_path) = log_path {
        use std::io::Write;
        let mut log = std::fs::File::create_new(log_path)?;
        log.write_all(&output.stdout)?;
        log.write_all(&output.stderr)?;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    print!("{stdout}");
    let passed_line = format!("test {test} ... ok");
    let passed = stdout.lines().any(|line| line == passed_line)
        && stdout
            .lines()
            .any(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"));
    if !output.status.success() || !passed {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
        return Err(format!(
            "step=client-settings test={test} observed={}",
            output.status
        )
        .into());
    }
    Ok(())
}
