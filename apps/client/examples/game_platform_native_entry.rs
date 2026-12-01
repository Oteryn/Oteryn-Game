//! Runs the native shell lifecycle against the qualification lane's real services.

use oteryn_client::character_selection::SelectionAction;
use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayEvent, PlayLink, PlayView};
use oteryn_client::reentry::Reentry;
use oteryn_client::{ClientBootstrap, GameplayEntryError, NativeLoginConfig};
use oteryn_session::{ActorPosition, CommandStatus, StepDisposition, StepOutcome};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

type Check<T> = Result<T, &'static str>;

fn checked<T>(step: &str, root: &str, result: Check<T>) -> Check<T> {
    match result {
        Ok(value) => {
            println!(
                "GAME_PLATFORM_EVIDENCE flow=native_entry step={step} result=PASS cause=none root=none"
            );
            Ok(value)
        }
        Err(cause) => {
            println!(
                "GAME_PLATFORM_EVIDENCE flow=native_entry step={step} result=FAIL cause={cause} root={root}"
            );
            Err(cause)
        }
    }
}

fn wait<T>(mut poll: impl FnMut() -> Option<Check<T>>, budget: Duration) -> Check<T> {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if let Some(result) = poll() {
            return result;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err("deadline_exceeded")
}

fn browser(work: &Path, url: &str) -> Check<()> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/qualification/game_platform/native_browser.py");
    let mut child = Command::new("python3")
        .arg(script)
        .arg(work)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| "browser_spawn_failed")?;
    let sent = child
        .stdin
        .take()
        .ok_or("browser_stdin_missing")
        .and_then(|mut pipe| writeln!(pipe, "{url}").map_err(|_| "browser_delivery_failed"));
    let status = child.wait().map_err(|_| "browser_wait_failed")?;
    sent?;
    status
        .success()
        .then_some(())
        .ok_or("browser_sign_in_failed")
}

fn admit(
    reentry: &mut Reentry,
    work: &Path,
    urls: &mpsc::Receiver<String>,
    browser_step: &str,
) -> Check<(PlayView, PlayLink)> {
    if !reentry.request() {
        return Err("reentry_request_refused");
    }
    let mut callback_completed = false;
    wait(
        || {
            if let Ok(url) = urls.try_recv() {
                if callback_completed {
                    return Some(Err("unexpected_second_browser_request"));
                }
                if let Err(cause) = checked(browser_step, "browser", browser(work, &url)) {
                    return Some(Err(cause));
                }
                callback_completed = true;
            }
            reentry.poll().map(|result| match result {
                Ok(play) if callback_completed => Ok(play),
                Ok(_) => Err("browser_callback_missing"),
                Err(GameplayEntryError::Rejected(class)) => {
                    eprintln!("Native entry public refusal: {class:?}");
                    Err(match class {
                        oteryn_platform_client::native_login::PublicClass::RetryLogin => "retry_login",
                        oteryn_platform_client::native_login::PublicClass::AuthenticationRequired => "authentication_required",
                        oteryn_platform_client::native_login::PublicClass::CharacterAlreadyActive => "character_already_active",
                        oteryn_platform_client::native_login::PublicClass::SessionUnavailable => "session_unavailable",
                        oteryn_platform_client::native_login::PublicClass::TemporarilyUnavailable => "temporarily_unavailable",
                        oteryn_platform_client::native_login::PublicClass::ClientUpdateRequired => "client_update_required",
                    })
                }
                Err(error) => {
                    eprintln!("Native entry refused: {error}");
                    Err("native_entry_refused")
                }
            })
        },
        Duration::from_secs(40),
    )
}

fn moved(outcome: &StepOutcome, expected: ActorPosition) -> Check<bool> {
    match outcome.disposition {
        StepDisposition::Blocked if outcome.world_spatial_delta.is_none() => Ok(false),
        StepDisposition::Moved
            if outcome.status == CommandStatus::Accepted
                && outcome.world_spatial_delta.as_ref().is_some_and(|delta| {
                    delta.value.actor_position == expected
                        && delta.server_sequence > outcome.result_server_sequence
                }) =>
        {
            Ok(true)
        }
        StepDisposition::Moved => Err("invalid_movement_receipt"),
        _ => Err("movement_refused"),
    }
}

fn step(view: &PlayView, link: &PlayLink) -> Check<(i32, i32, i16)> {
    // Try each cardinal neighbor once. Only a typed, delta-free block permits
    // trying another direction. Stop at the first committed move.
    for direction in [StepDir::East, StepDir::West, StepDir::North, StepDir::South] {
        let target = direction.from(view.own());
        let expected = ActorPosition {
            x: target.x,
            y: target.y,
            floor: view.floor(),
        };
        link.request(direction);
        let committed = wait(
            || match link.poll() {
                Some(PlayEvent::Stepped(outcome)) => Some(moved(&outcome, expected)),
                Some(PlayEvent::Ended(_) | PlayEvent::LoggedOut) => {
                    Some(Err("session_ended_during_move"))
                }
                _ => None,
            },
            Duration::from_secs(5),
        )?;
        if committed {
            return Ok((target.x, target.y, view.floor()));
        }
    }
    Err("all_cardinal_neighbors_blocked")
}

fn logout(link: &PlayLink) -> Check<()> {
    link.request_logout();
    wait(
        || match link.poll() {
            Some(PlayEvent::LoggedOut) => Some(Ok(())),
            Some(PlayEvent::LogoutRefused(reason)) => {
                eprintln!("Native logout refusal: {reason:?}");
                Some(Err("logout_refused"))
            }
            Some(PlayEvent::Ended(_)) => Some(Err("session_ended_without_logout")),
            _ => None,
        },
        Duration::from_secs(10),
    )
}

fn inventory_checkpoint(work: &Path, phase: &str) -> Check<()> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/qualification/game_platform/inventory_snapshot.py");
    let status = Command::new("python3")
        .arg(script)
        .arg(work)
        .arg(phase)
        .status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err("inventory_checkpoint_failed"),
        Err(_) => checked(
            "inventory_currency",
            "harness",
            Err("snapshot_launch_failed"),
        ),
    }
}

fn topology(work: &Path) -> Check<NativeLoginConfig> {
    fn read(path: &Path) -> Check<Value> {
        let bytes = std::fs::read(path).map_err(|_| "topology_unreadable")?;
        serde_json::from_slice(&bytes).map_err(|_| "topology_invalid")
    }
    let urls = read(&work.join("portal-report.json"))?;
    let identity = read(&work.join("identity.json"))?;
    let route = &urls["seed"]["route"];
    let world = route["worldId"].as_str().ok_or("world_missing")?.to_owned();
    let channel = route["channelId"]
        .as_str()
        .ok_or("channel_missing")?
        .to_owned();
    let mut config = NativeLoginConfig::from_env(|name| match name {
        "OTERYN_PLATFORM_URL" => urls["baseUrls"]["public"].as_str().map(str::to_owned),
        "OTERYN_GATEWAY_URL" => urls["baseUrls"]["gateway"].as_str().map(str::to_owned),
        "OTERYN_OAUTH_CLIENT_ID" => identity["client"].as_str().map(str::to_owned),
        "OTERYN_CHARACTER_ID" => std::env::var("GAME_PLATFORM_CHARACTER_ID").ok(),
        "OTERYN_DEV_ROOT" => std::env::var("GAME_PLATFORM_GAMEPLAY_CERT").ok(),
        _ => None,
    })
    .map_err(|_| "native_configuration_invalid")?
    .ok_or("native_configuration_missing")?;
    config.callback_timeout = Duration::from_secs(30);
    config.preference_path = Some(work.join("native-preferences.json"));
    config.select_character = Arc::new(move |rows, preselect, _| {
        if rows.iter().any(|row| {
            row.available
                && row.character.character_id == preselect
                && row.character.world_id == world
                && row.channels.iter().any(|choice| choice.id == channel)
        }) {
            println!(
                "GAME_PLATFORM_EVIDENCE flow=native_entry step=character_selection result=PASS cause=none root=none"
            );
            SelectionAction::Play {
                character_id: preselect.to_owned(),
                channel_id: Some(channel.clone()),
            }
        } else {
            println!(
                "GAME_PLATFORM_EVIDENCE flow=native_entry step=character_selection result=FAIL cause=seeded_character_or_channel_missing root=platform_directory"
            );
            SelectionAction::Cancel
        }
    });
    Ok(config)
}

fn journey() -> Check<()> {
    let work = checked(
        "configuration",
        "harness",
        std::env::var_os("GAME_PLATFORM_WORK")
            .map(PathBuf::from)
            .ok_or("work_directory_missing"),
    )?;
    let mut config = checked("topology", "harness", topology(&work))?;
    let (sender, urls) = mpsc::channel();
    config.open_browser = Arc::new(move |url| sender.send(url.to_owned()).is_ok());
    let client = checked(
        "runtime",
        "client",
        ClientBootstrap::new().map_err(|_| "runtime_creation_failed"),
    )?;
    let mut reentry = Reentry::new(client.with_native_login(config).with_shared_frontend());

    let (view, link) = checked(
        "admission",
        "native_entry",
        admit(&mut reentry, &work, &urls, "login_browser"),
    )?;
    inventory_checkpoint(&work, "first_admission")?;
    let position = checked("move", "gameplay", step(&view, &link))?;
    checked("logout", "gameplay", logout(&link))?;
    reentry.leave_play();
    drop(link);
    drop(view);

    let (view, link) = checked(
        "readmission",
        "native_entry",
        admit(&mut reentry, &work, &urls, "relogin_browser"),
    )?;
    inventory_checkpoint(&work, "relogin")?;
    checked(
        "position",
        "gameplay",
        (view.map_center() == position)
            .then_some(())
            .ok_or("relogin_position_mismatch"),
    )?;
    checked("final_logout", "gameplay", logout(&link))?;
    reentry.leave_play();
    reentry.shutdown();
    Ok(())
}

fn main() -> ExitCode {
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(journey)
        .map_err(|_| "worker_spawn_failed")
        .and_then(|worker| worker.join().map_err(|_| "worker_panicked"));
    match result {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(_)) => ExitCode::FAILURE,
        Err(cause) => {
            let _ = checked::<()>("worker", "harness", Err(cause));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_session::{AppliedDelta, WorldSpatialObservation};

    #[test]
    fn native_entry_move_requires_acceptance_and_the_exact_server_delta() {
        let expected = ActorPosition {
            x: 12,
            y: 9,
            floor: -7,
        };
        let mut outcome = StepOutcome {
            command_id: 1,
            status: CommandStatus::Accepted,
            disposition: StepDisposition::Moved,
            step_wait_ms: 100,
            result_server_sequence: 2,
            world_spatial_delta: None,
            world_object_overlay_delta: None,
            gate_message_id: None,
        };
        assert_eq!(moved(&outcome, expected), Err("invalid_movement_receipt"));
        outcome.world_spatial_delta = Some(AppliedDelta {
            server_sequence: 3,
            base_revision: 1,
            new_revision: 2,
            value: WorldSpatialObservation {
                content_generation: [1; 32],
                actor_position: expected,
            },
        });
        assert_eq!(moved(&outcome, expected), Ok(true));
        assert_eq!(
            moved(&outcome, ActorPosition { x: 13, ..expected }),
            Err("invalid_movement_receipt"),
        );
        outcome.disposition = StepDisposition::Blocked;
        assert_eq!(moved(&outcome, expected), Err("movement_refused"));
        outcome.world_spatial_delta = None;
        assert_eq!(moved(&outcome, expected), Ok(false));
    }
}
