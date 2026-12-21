use serde::Serialize;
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
#[derive(Clone, Copy)]
pub(super) enum UnitVerb {
    Start,
    Stop,
}

impl UnitVerb {
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Start => &["--job-mode=fail", "--no-block", "start", GAME_UNIT],
            Self::Stop => &["--job-mode=fail", "stop", GAME_UNIT],
        }
    }
}
const QUERY_BUDGET: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) enum UnitState {
    Stopped,
    Failed,
    Running(String),
    Unknown,
}

impl UnitState {
    pub(super) fn is_quiescent(&self) -> bool {
        matches!(self, Self::Stopped | Self::Failed)
    }
}

pub(super) enum UnitCall {
    NotIssued,
    IssuedUnknown,
    // Start acknowledges enqueue. Stop waits for the job to finish.
    Acknowledged,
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
                "--property=LoadState,ActiveState,SubState,MainPID,ControlPID,KillMode,Restart,InvocationID",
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
    if property("LoadState")? != "loaded"
        || property("KillMode")? != "control-group"
        || property("Restart")? != "no"
    {
        return Err(());
    }
    let invocation = property("InvocationID")?;
    match property("ActiveState")? {
        state @ ("inactive" | "failed")
            if property("MainPID")? == "0" && property("ControlPID")? == "0" =>
        {
            Ok(if state == "failed" {
                UnitState::Failed
            } else {
                UnitState::Stopped
            })
        }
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

pub(super) async fn start(deadline: Instant, use_sudo: bool) -> UnitCall {
    invoke(UnitVerb::Start, deadline, use_sudo).await
}

pub(super) async fn invoke(verb: UnitVerb, deadline: Instant, use_sudo: bool) -> UnitCall {
    if Instant::now() >= deadline {
        return UnitCall::NotIssued;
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
        .args(verb.args())
        .stdout(Stdio::null())
        .spawn()
    else {
        return UnitCall::NotIssued;
    };
    match timeout_at(deadline, child.wait()).await {
        Ok(Ok(status)) if status.success() => UnitCall::Acknowledged,
        // A nonzero exit or a timeout can follow an accepted systemd job.
        _ => UnitCall::IssuedUnknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiescent_failed_unit_is_recognized_for_start() {
        let failed = "LoadState=loaded\nKillMode=control-group\nRestart=no\nActiveState=failed\nMainPID=0\nControlPID=0\nInvocationID=\n";
        assert!(matches!(parse_observation(failed), Ok(state) if state != UnitState::Unknown));
        let busy = failed.replace("ControlPID=0", "ControlPID=17");
        assert_eq!(parse_observation(&busy), Ok(UnitState::Unknown));
    }

    #[test]
    fn deployed_privilege_matches_only_fixed_start_command() {
        let rule = include_str!(
            "../../../../../deploy/admin-host-lifecycle/oteryn-host-lifecycle.sudoers"
        );
        let expected = [UnitVerb::Start].map(|verb| {
            format!(
                "oteryn-host-lifecycle ALL=(root) NOPASSWD: {SYSTEMCTL} {} {}",
                SYSTEM_ARGS.join(" "),
                verb.args().join(" ").replace('=', "\\="),
            )
        });
        assert_eq!(
            rule.lines()
                .filter(|line| !line.starts_with('#') && !line.is_empty())
                .collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn shipped_game_unit_is_controllable_and_starts_from_the_selections() {
        use super::super::{STOP_BUDGET, pointer};
        let unit = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../deploy/admin-host-lifecycle/oteryn-game-server.service"
        ));
        let values = |key: &str| {
            unit.lines()
                .filter_map(|line| line.strip_prefix(key)?.strip_prefix('='))
                .collect::<Vec<_>>()
        };
        // `parse_observation` refuses any other value of these two.
        assert_eq!(values("KillMode"), ["control-group"]);
        assert_eq!(values("Restart"), ["no"]);
        let stop = values("TimeoutStopSec")
            .first()
            .and_then(|seconds| seconds.parse().ok())
            .map(Duration::from_secs);
        assert!(stop.is_some_and(|stop| stop < STOP_BUDGET));

        let mounted = values("BindReadOnlyPaths").join(" ");
        let copied = values("ExecStartPre").join(" ");
        for (slot, inputs) in [
            (pointer::RELEASE, &mounted),
            (pointer::NODESPEC, &mounted),
            (pointer::LAUNCH, &copied),
            (pointer::CERTIFICATE, &copied),
        ] {
            assert!(
                inputs.contains(&format!("/activation/{}", slot.link)),
                "{} is not read from its selection",
                slot.link
            );
        }
    }

    #[test]
    fn systemd_observation_requires_loaded_unit_and_a_real_invocation() {
        assert_eq!(
            parse_observation(
                "LoadState=loaded\nKillMode=control-group\nRestart=no\nActiveState=inactive\nMainPID=0\nControlPID=0\nInvocationID=\n"
            ),
            Ok(UnitState::Stopped)
        );
        assert_eq!(
            parse_observation(
                "LoadState=loaded\nKillMode=control-group\nRestart=no\nActiveState=active\nSubState=running\nMainPID=42\nInvocationID=\n"
            ),
            Ok(UnitState::Unknown)
        );
        assert_eq!(
            parse_observation("LoadState=not-found\nActiveState=inactive\nInvocationID=\n"),
            Err(())
        );
        assert_eq!(
            parse_observation(
                "LoadState=loaded\nKillMode=control-group\nRestart=no\nActiveState=active\nSubState=running\nMainPID=42\nInvocationID=\nInvocationID=x\n"
            ),
            Err(())
        );
        assert_eq!(
            parse_observation(
                "LoadState=loaded\nKillMode=control-group\nRestart=no\nActiveState=inactive\nMainPID=0\nControlPID=24\nInvocationID=\n"
            ),
            Ok(UnitState::Unknown)
        );
        let invocation = "0c6bd66e9f5fa0c3c927b00460ff211a";
        assert_eq!(
            parse_observation(&format!(
                "LoadState=loaded\nKillMode=control-group\nRestart=no\nActiveState=active\nSubState=running\nMainPID=42\nInvocationID={invocation}\n"
            )),
            Ok(UnitState::Running(invocation.into()))
        );
    }
}
