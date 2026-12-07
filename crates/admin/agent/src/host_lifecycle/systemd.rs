use std::process::Stdio;
use std::time::Duration;
use tokio::{
    process::Command,
    time::{Instant, timeout_at},
};

const GAME_UNIT: &str = "oteryn-game-server.service";
const SYSTEMCTL: &str = "/usr/bin/systemctl";
const SUDO: &str = "/usr/bin/sudo";
const SYSTEM_ARGS: [&str; 3] = ["--system", "--no-ask-password", "--no-pager"];
const START_ARGS: [&str; 3] = ["--job-mode=fail", "start", GAME_UNIT];
const QUERY_BUDGET: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum UnitState {
    Stopped,
    Running(String),
    Unknown,
}

pub(super) enum StartCall {
    NotIssued,
    IssuedUnknown,
    JobCompleted,
}

fn configure(command: &mut Command) -> &mut Command {
    command
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
}

pub(super) async fn observe(deadline: Instant) -> Result<UnitState, ()> {
    let read_deadline = deadline.min(Instant::now() + QUERY_BUDGET);
    let output = timeout_at(
        read_deadline,
        configure(&mut Command::new(SYSTEMCTL))
            .args(SYSTEM_ARGS)
            .args([
                "show",
                "--property=LoadState,ActiveState,SubState,MainPID,InvocationID",
                GAME_UNIT,
            ])
            .output(),
    )
    .await
    .map_err(|_| ())?
    .map_err(|_| ())?;
    if !output.status.success() {
        return Err(());
    }
    parse_observation(std::str::from_utf8(&output.stdout).map_err(|_| ())?)
}

fn parse_observation(properties: &str) -> Result<UnitState, ()> {
    let property = |name| {
        let mut values = properties.lines().filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key == name).then_some(value)
        });
        let value = values.next().ok_or(())?;
        if values.next().is_some() {
            return Err(());
        }
        Ok(value)
    };
    if property("LoadState")? != "loaded" {
        return Err(());
    }
    let invocation = property("InvocationID")?;
    match property("ActiveState")? {
        "inactive" => Ok(UnitState::Stopped),
        "active"
            if property("SubState")? == "running"
                && property("MainPID")?.parse::<u32>().is_ok_and(|pid| pid > 0)
                && invocation.len() == 32
                && invocation.bytes().all(|b| b.is_ascii_hexdigit())
                && invocation.bytes().any(|b| b != b'0') =>
        {
            Ok(UnitState::Running(invocation.into()))
        }
        _ => Ok(UnitState::Unknown),
    }
}

pub(super) async fn start(deadline: Instant, use_sudo: bool) -> StartCall {
    if Instant::now() >= deadline {
        return StartCall::NotIssued;
    }
    let mut command = if use_sudo {
        let mut sudo = Command::new(SUDO);
        sudo.args(["-n", "--", SYSTEMCTL]);
        sudo
    } else {
        Command::new(SYSTEMCTL)
    };
    let Ok(mut child) = configure(&mut command)
        .args(SYSTEM_ARGS)
        .args(START_ARGS)
        .stdout(Stdio::null())
        .spawn()
    else {
        return StartCall::NotIssued;
    };
    match timeout_at(deadline, child.wait()).await {
        Ok(Ok(status)) if status.success() => StartCall::JobCompleted,
        // A nonzero exit or a timeout can follow an accepted systemd job.
        _ => StartCall::IssuedUnknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deployed_privilege_matches_only_the_fixed_start_command() {
        let rule = include_str!(
            "../../../../../deploy/admin-host-lifecycle/oteryn-host-lifecycle.sudoers"
        );
        assert_eq!(
            rule.lines()
                .filter(|line| !line.starts_with('#') && !line.is_empty())
                .collect::<Vec<_>>(),
            [format!(
                "oteryn-host-lifecycle ALL=(root) NOPASSWD: {SYSTEMCTL} {} {}",
                SYSTEM_ARGS.join(" "),
                START_ARGS.join(" ").replace('=', "\\="),
            )]
        );
    }

    #[test]
    fn systemd_observation_requires_loaded_unit_and_a_real_invocation() {
        assert_eq!(
            parse_observation("LoadState=loaded\nActiveState=inactive\nInvocationID=\n"),
            Ok(UnitState::Stopped)
        );
        assert_eq!(
            parse_observation(
                "LoadState=loaded\nActiveState=active\nSubState=running\nMainPID=42\nInvocationID=\n"
            ),
            Ok(UnitState::Unknown)
        );
        assert_eq!(
            parse_observation("LoadState=not-found\nActiveState=inactive\nInvocationID=\n"),
            Err(())
        );
        assert_eq!(
            parse_observation(
                "LoadState=loaded\nActiveState=active\nSubState=running\nMainPID=42\nInvocationID=\nInvocationID=x\n"
            ),
            Err(())
        );
        let invocation = "0c6bd66e9f5fa0c3c927b00460ff211a";
        assert_eq!(
            parse_observation(&format!(
                "LoadState=loaded\nActiveState=active\nSubState=running\nMainPID=42\nInvocationID={invocation}\n"
            )),
            Ok(UnitState::Running(invocation.into()))
        );
    }
}
