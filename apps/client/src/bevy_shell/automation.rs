//! Drives the installed desktop widgets and records the native owners' milestones.
use super::{
    game_ui::modal::ModalGuard,
    gameplay_dialogs::Reply,
    login::LoginControl,
    owner::{HostOwner, Phase},
    selection::PickerControl,
    ui::{Control, toolbar::grid::ControlButton},
};
use crate::automation::{
    Driver, Input, Observation, Scenario, StepKind, Transition,
    trace::{Milestone, Trace},
};
use bevy::{ecs::system::SystemParam, prelude::*, ui::InteractionDisabled, ui_widgets::Activate};
use serde::Serialize;
use std::{
    cell::{Cell, RefCell},
    fs::File,
    io::{self, Write},
    path::Path,
    rc::Rc,
    time::Instant,
};

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    LoginScreenReady,
    LoginStarted,
    OauthRedirectReceived,
    CharacterSelected,
    Admitted,
    SnapshotCommitted,
    LoggedOut,
    StepOk {
        index: usize,
        step: StepKind,
    },
    StepFailed {
        index: usize,
        step: StepKind,
        reason: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        admission_error: Option<&'static str>,
    },
    ScenarioFailed {
        reason: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        admission_error: Option<&'static str>,
    },
}

/// The public `GameplayEntryError` variant name; it never carries the variant's data.
pub(super) fn admission_error(error: &crate::GameplayEntryError) -> &'static str {
    use crate::GameplayEntryError as Error;
    match error {
        Error::NativeProtocolUnavailable => "NativeProtocolUnavailable",
        Error::InvalidConfiguration => "InvalidConfiguration",
        Error::PreselectedCharacterUnavailable => "PreselectedCharacterUnavailable",
        Error::WorldUnavailable => "WorldUnavailable",
        Error::DirectoryEmpty => "DirectoryEmpty",
        Error::DirectoryDisabled => "DirectoryDisabled",
        Error::DirectoryUnavailable => "DirectoryUnavailable",
        Error::DirectoryInvalid => "DirectoryInvalid",
        Error::DirectoryRequestFailed => "DirectoryRequestFailed",
        Error::TopologySelectionRequired => "TopologySelectionRequired",
        Error::TopologyUnavailable => "TopologyUnavailable",
        Error::CharacterWorldMismatch => "CharacterWorldMismatch",
        Error::ChannelFull => "ChannelFull",
        Error::PremiumRequired { .. } => "PremiumRequired",
        Error::ClientUpdateRequired { .. } => "ClientUpdateRequired",
        Error::Maintenance { .. } => "Maintenance",
        Error::Rejected(_) => "Rejected",
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Status {
    Running,
    Passed,
    Failed,
}

#[cfg(feature = "e2e-automation")]
type HostResult = Result<(), Box<dyn std::error::Error>>;

pub(super) struct Run {
    scenario: RefCell<Option<Scenario>>,
    log: Rc<RefCell<File>>,
    status: Rc<Cell<Status>>,
    start: Instant,
}

impl Run {
    #[cfg(feature = "e2e-automation")]
    pub(super) fn from_env() -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let Some(path) = std::env::var_os("OTERYN_CLIENT_SCENARIO") else {
            return Ok(None);
        };
        let path = Path::new(&path);
        let log_path = std::env::var_os("OTERYN_CLIENT_EVENT_LOG")
            .ok_or("OTERYN_CLIENT_EVENT_LOG is required with a scenario")?;
        // Read before opening the log, even when both paths refer to the same file.
        let source = std::fs::read_to_string(path);
        let mut log = open_event_log(Path::new(&log_path))?;
        let scenario = source
            .map_err(|_| "cannot read scenario")
            .and_then(|source| {
                Scenario::parse(
                    &source,
                    path.extension()
                        .and_then(|v| v.to_str())
                        .unwrap_or_default(),
                )
            });
        let scenario = match scenario {
            Ok(scenario) => scenario,
            Err(reason) => {
                write_event(
                    &mut log,
                    Event::ScenarioFailed {
                        reason,
                        admission_error: None,
                    },
                )?;
                return Err(reason.into());
            }
        };
        Ok(Some(Self {
            scenario: RefCell::new(Some(scenario)),
            log: Rc::new(RefCell::new(log)),
            status: Rc::new(Cell::new(Status::Running)),
            start: Instant::now(),
        }))
    }

    pub(super) fn install(&self, app: &mut App) {
        let Some(scenario) = self.scenario.take() else {
            return;
        };
        let trace = Trace::default();
        app.world_mut().non_send_mut::<HostOwner>().automation_trace = Some(trace.clone());
        app.insert_non_send(Runner {
            driver: Driver::new(scenario, self.start),
            log: Rc::clone(&self.log),
            status: Rc::clone(&self.status),
            trace,
            channel: std::env::var("OTERYN_CHANNEL")
                .ok()
                .filter(|channel| !channel.is_empty()),
            reported: 0,
            screen_ready: false,
        })
        .add_systems(Last, drive);
    }

    #[cfg(feature = "e2e-automation")]
    pub(super) fn verify_exit(self, result: HostResult) -> HostResult {
        match self.status.get() {
            Status::Passed => result,
            Status::Failed => result.and(Err("scenario failed".into())),
            Status::Running => {
                let reason = if result.is_ok() {
                    "client_exited_early"
                } else {
                    "client_startup_failed"
                };
                write_event(
                    &mut self.log.borrow_mut(),
                    Event::ScenarioFailed {
                        reason,
                        admission_error: None,
                    },
                )?;
                result.and(Err(reason.into()))
            }
        }
    }
}

fn open_event_log(path: &Path) -> io::Result<File> {
    let invalid_path = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "OTERYN_CLIENT_EVENT_LOG must name a new or regular file",
        )
    };
    let exists = match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => true,
        Ok(_) => return Err(invalid_path()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    let mut options = File::options();
    options.write(true).create_new(!exists);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        // The path can change between the metadata check and open.
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let log = options.open(path)?;
    if !log.metadata()?.is_file() {
        return Err(invalid_path());
    }
    if exists {
        log.set_len(0)?;
    }
    Ok(log)
}

fn write_event(log: &mut File, event: Event) -> io::Result<()> {
    let mut line = serde_json::to_vec(&event)?;
    line.push(b'\n');
    log.write_all(&line)
}

#[cfg(all(test, unix))]
#[test]
fn automation_event_log_rejects_fifo_without_blocking() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("events.jsonl");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()?
            .success()
    );
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(open_event_log(&path));
    });
    let error = receive
        .recv_timeout(std::time::Duration::from_secs(5))?
        .err()
        .ok_or("the FIFO was accepted as an event log")?;
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(
        error.to_string(),
        "OTERYN_CLIENT_EVENT_LOG must name a new or regular file"
    );
    Ok(())
}

struct Runner {
    driver: Driver,
    log: Rc<RefCell<File>>,
    status: Rc<Cell<Status>>,
    trace: Trace,
    channel: Option<String>,
    reported: u8,
    screen_ready: bool,
}

impl Runner {
    fn report(&self, event: Event) -> std::io::Result<()> {
        write_event(&mut self.log.borrow_mut(), event)
    }

    fn report_milestones(&mut self, flags: u8) -> std::io::Result<()> {
        for (milestone, event) in [
            (Milestone::LoginStarted, Event::LoginStarted),
            (
                Milestone::OauthRedirectReceived,
                Event::OauthRedirectReceived,
            ),
            (Milestone::CharacterSelected, Event::CharacterSelected),
            (Milestone::Admitted, Event::Admitted),
            (Milestone::SnapshotCommitted, Event::SnapshotCommitted),
            (Milestone::LoggedOut, Event::LoggedOut),
        ] {
            if milestone.observed(flags) && !milestone.observed(self.reported) {
                self.report(event)?;
            }
        }
        self.reported = flags;
        Ok(())
    }

    fn advance(
        &mut self,
        targets: &[Option<Entity>; Input::ALL.len()],
        failure: Option<&'static str>,
        admission_error: Option<&'static str>,
        commands: &mut Commands,
    ) -> std::io::Result<Option<Status>> {
        let flags = self.trace.flags();
        self.report_milestones(flags)?;
        let available = targets.map(|target| target.is_some());
        if available[Input::SubmitLogin as usize] && !self.screen_ready {
            self.report(Event::LoginScreenReady)?;
            self.screen_ready = true;
        }
        let observation = Observation {
            available,
            oauth_received: Milestone::OauthRedirectReceived.observed(flags),
            character_selected: Milestone::CharacterSelected.observed(flags),
            admitted: Milestone::Admitted.observed(flags),
            snapshot_committed: Milestone::SnapshotCommitted.observed(flags),
            logged_out: Milestone::LoggedOut.observed(flags),
            failure: if Milestone::AdmissionFailed.observed(flags) {
                Some("admission_failed")
            } else if Milestone::SessionEnded.observed(flags) {
                Some("session_ended")
            } else {
                failure
            },
        };
        match self.driver.advance(Instant::now(), &observation) {
            Transition::Wait => Ok(None),
            Transition::Activate(input) => {
                if let Some(entity) = targets[input as usize] {
                    commands.trigger(Activate { entity });
                }
                Ok(None)
            }
            Transition::StepOk { index, kind } => {
                self.report(Event::StepOk { index, step: kind })?;
                Ok(None)
            }
            Transition::Failed {
                index,
                kind,
                reason,
            } => {
                let admission_error = admission_error.filter(|_| reason == "admission_failed");
                self.report(match kind {
                    Some(step) => Event::StepFailed {
                        index,
                        step,
                        reason,
                        admission_error,
                    },
                    None => Event::ScenarioFailed {
                        reason,
                        admission_error,
                    },
                })?;
                Ok(Some(Status::Failed))
            }
            Transition::Finished => Ok(Some(Status::Passed)),
        }
    }
}

type Widgets<'w, 's, T> = Query<'w, 's, (Entity, &'static T), Without<InteractionDisabled>>;

#[derive(SystemParam)]
struct Controls<'w, 's> {
    sign_in: Widgets<'w, 's, Control>,
    login: Widgets<'w, 's, LoginControl>,
    picker: Widgets<'w, 's, PickerControl>,
    toolbar: Widgets<'w, 's, ControlButton>,
    dialog: Widgets<'w, 's, Reply>,
    guard: ModalGuard<'w, 's>,
}

impl Controls<'_, '_> {
    fn available(&self, controls: impl Iterator<Item = Entity>) -> Option<Entity> {
        controls
            .into_iter()
            .find(|&entity| self.guard.allows(entity))
    }
}

fn drive(
    mut commands: Commands,
    mut runner: NonSendMut<Runner>,
    owner: NonSend<HostOwner>,
    controls: Controls,
    mut exit: MessageWriter<AppExit>,
) {
    if runner.status.get() != Status::Running {
        return;
    }
    let mut targets = [None; Input::ALL.len()];
    targets[Input::OpenLogin as usize] = controls.available(
        controls
            .sign_in
            .iter()
            .filter_map(|(entity, control)| matches!(control, Control::Login).then_some(entity)),
    );
    targets[Input::SubmitLogin as usize] =
        controls.available(controls.login.iter().filter_map(|(entity, control)| {
            matches!(control, LoginControl::Submit).then_some(entity)
        }));
    let mut failure = (owner.phase == Phase::Closed).then_some("client_closed");
    if let Some(request) = owner.selection.topology_pending() {
        let world = &owner.login.form.settings.world_ref;
        let channel = runner.channel.as_deref();
        let mut matches = request
            .worlds
            .iter()
            .enumerate()
            .filter(|(_, choice)| world.is_empty() || *world == choice.id)
            .flat_map(|(world, choice)| {
                choice
                    .channels
                    .iter()
                    .enumerate()
                    .filter_map(move |(index, choice)| {
                        channel
                            .is_none_or(|expected| expected == choice.id)
                            .then_some((world, index))
                    })
            });
        match (matches.next(), matches.next()) {
            (Some((world, channel)), None) => {
                let id = format!("selection.topology.{world}.{channel}");
                targets[Input::ChooseRoute as usize] =
                    controls.available(controls.picker.iter().filter_map(|(entity, control)| {
                        (control.request_id == request.id && control.id == id).then_some(entity)
                    }));
            }
            _ => failure = Some("world_or_channel_missing_or_ambiguous"),
        }
    }
    if let Some(request) = owner.selection.pending() {
        targets[Input::PlayCharacter as usize] =
            controls.available(controls.picker.iter().filter_map(|(entity, control)| {
                (control.request_id == request.id && control.id == "selection.play")
                    .then_some(entity)
            }));
    }
    targets[Input::RequestLogout as usize] =
        controls.available(controls.toolbar.iter().filter_map(|(entity, control)| {
            matches!(control, ControlButton::Logout).then_some(entity)
        }));
    targets[Input::ConfirmLogout as usize] = controls.available(
        controls
            .dialog
            .iter()
            .filter_map(|(entity, reply)| reply.confirms_logout().then_some(entity)),
    );
    let status = match runner.advance(
        &targets,
        failure,
        owner.automation_admission_error,
        &mut commands,
    ) {
        Ok(None) => return,
        Ok(Some(status)) => status,
        Err(_) => Status::Failed,
    };
    runner.status.set(status);
    exit.write(if status == Status::Passed {
        AppExit::Success
    } else {
        AppExit::error()
    });
}

#[test]
fn failed_admission_event_carries_public_error_variant() -> Result<(), Box<dyn std::error::Error>> {
    use crate::GameplayEntryError;
    use oteryn_platform_client::native_login::PublicClass;

    use GameplayEntryError as Error;
    for (error, expected) in [
        (
            Error::NativeProtocolUnavailable,
            "NativeProtocolUnavailable",
        ),
        (Error::InvalidConfiguration, "InvalidConfiguration"),
        (
            Error::PreselectedCharacterUnavailable,
            "PreselectedCharacterUnavailable",
        ),
        (Error::WorldUnavailable, "WorldUnavailable"),
        (Error::DirectoryEmpty, "DirectoryEmpty"),
        (Error::DirectoryDisabled, "DirectoryDisabled"),
        (Error::DirectoryUnavailable, "DirectoryUnavailable"),
        (Error::DirectoryInvalid, "DirectoryInvalid"),
        (Error::DirectoryRequestFailed, "DirectoryRequestFailed"),
        (
            Error::TopologySelectionRequired,
            "TopologySelectionRequired",
        ),
        (Error::TopologyUnavailable, "TopologyUnavailable"),
        (Error::CharacterWorldMismatch, "CharacterWorldMismatch"),
        (Error::ChannelFull, "ChannelFull"),
        (Error::PremiumRequired { feature: None }, "PremiumRequired"),
        (
            Error::ClientUpdateRequired {
                manual_download_url: "https://example.invalid/private-fixture".into(),
                updater_started: true,
            },
            "ClientUpdateRequired",
        ),
        (
            Error::Maintenance {
                retry_at: Instant::now(),
            },
            "Maintenance",
        ),
        (Error::Rejected(PublicClass::SessionUnavailable), "Rejected"),
    ] {
        for (source, event_name) in [
            (r#"{"steps":[]}"#, "scenario_failed"),
            (
                r#"{"steps":[{"kind":"login","timeout_seconds":30}]}"#,
                "step_failed",
            ),
        ] {
            let log = tempfile::NamedTempFile::new()?;
            let run = Run {
                scenario: RefCell::new(Some(Scenario::parse(source, "json")?)),
                log: Rc::new(RefCell::new(log.reopen()?)),
                status: Rc::new(Cell::new(Status::Running)),
                start: Instant::now(),
            };
            let mut app = App::new();
            app.insert_non_send(HostOwner::new(None)?);
            run.install(&mut app);
            app.world_mut()
                .non_send_mut::<HostOwner>()
                .finish_admission(Err(error.clone()), None);
            app.update();
            let raw = std::fs::read_to_string(log.path())?;
            assert!(!raw.contains("private-fixture"));
            let event: serde_json::Value = serde_json::from_str(raw.trim())?;
            assert_eq!(event["event"], event_name);
            assert_eq!(event["reason"], "admission_failed");
            assert_eq!(event["admission_error"], expected);
        }
    }
    Ok(())
}
