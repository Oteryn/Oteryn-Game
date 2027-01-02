//! Drives the installed desktop widgets and records the native owners' milestones.
mod survey;

use super::{
    game_ui::{hud_panes::TitleButton, modal::ModalGuard},
    gameplay_dialogs::Reply,
    input::ChatComposer,
    login::LoginControl,
    login_state::keeps_sign_in,
    owner::{HostOwner, Phase},
    selection::{PickerControl, PickerState},
    ui::{Control, toolbar::grid::ControlButton},
};
use crate::{
    automation::{
        Driver, Input, MoveReplies, Observation, Scenario, StepKind, Transition,
        survey::{Finding, Verdict},
        trace::{Milestone, Trace},
    },
    input::StepDir,
    play::StepReceipt,
};
use bevy::{
    ecs::system::SystemParam, input::keyboard::KeyboardInput, input_focus::InputFocus, prelude::*,
    text::EditableText, ui::InteractionDisabled, ui_widgets::Activate, window::PrimaryWindow,
};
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
    /// The server's reply to the accepted one-tile move, as the play view received it.
    MoveAccepted {
        receipt: StepReceipt,
    },
    /// A step reply that did not move the character; its `disposition` says why.
    MoveRefused {
        receipt: StepReceipt,
    },
    LoggedOut,
    /// One result of a `survey` step.
    Check(Finding),
    StepOk {
        index: usize,
        step: StepKind,
    },
    StepFailed {
        index: usize,
        step: StepKind,
        reason: &'static str,
        /// `GameplayEntryError::class` when the reason is `admission_failed`.
        #[serde(skip_serializing_if = "Option::is_none")]
        class: Option<&'static str>,
    },
    ScenarioFailed {
        reason: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        class: Option<&'static str>,
    },
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Status {
    Running,
    Passed,
    Failed,
}

type HostResult = Result<(), Box<dyn std::error::Error>>;

pub(super) struct Run {
    scenario: RefCell<Option<Scenario>>,
    log: Rc<RefCell<File>>,
    status: Rc<Cell<Status>>,
    start: Instant,
}

impl Run {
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
                        class: None,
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
            keeps_sign_in: keeps_sign_in(),
            channel: std::env::var("OTERYN_CHANNEL")
                .ok()
                .filter(|channel| !channel.is_empty()),
            reported: 0,
            screen_ready: false,
            step_replies: 0,
            survey: None,
            escaped: None,
            broken: false,
            leaving: false,
        })
        .add_systems(Last, drive);
    }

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
                        class: None,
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
    /// The run may use the remembered sign-in of its profile.
    keeps_sign_in: bool,
    channel: Option<String>,
    reported: u8,
    screen_ready: bool,
    /// The latest step reply already checked for a refusal.
    step_replies: u64,
    survey: Option<survey::Survey>,
    /// When a control was last pressed, or Escape to uncover the logout button.
    escaped: Option<Instant>,
    /// A survey found something that does not work.
    broken: bool,
    /// The run already failed and only logs the character out.
    leaving: bool,
}

impl Runner {
    fn report(&self, event: Event) -> std::io::Result<()> {
        write_event(&mut self.log.borrow_mut(), event)
    }

    fn finish_survey(&mut self) -> std::io::Result<()> {
        for finding in self
            .survey
            .take()
            .map_or_else(Vec::new, survey::Survey::finish)
        {
            self.broken |= finding.result == Verdict::Broken;
            self.report(Event::Check(finding))?;
        }
        Ok(())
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
        owner: &mut HostOwner,
        commands: &mut Commands,
    ) -> std::io::Result<Option<Status>> {
        let receipt = owner
            .play
            .as_ref()
            .and_then(|play| play.view.step_receipt());
        let flags = self.trace.flags();
        self.report_milestones(flags)?;
        let available = targets.map(|target| target.is_some());
        if available[Input::SubmitLogin as usize] && !self.screen_ready {
            self.report(Event::LoginScreenReady)?;
            self.screen_ready = true;
        }
        if let Some(receipt) = receipt {
            let (count, accepted_move) = receipt.accepted_move();
            if count > self.step_replies && !accepted_move {
                self.report(Event::MoveRefused { receipt })?;
            }
            self.step_replies = count;
        }
        let observation = Observation {
            available,
            // A remembered device signs in without a browser, so no redirect ever arrives.
            oauth_received: self.keeps_sign_in || Milestone::OauthRedirectReceived.observed(flags),
            // Quick login of a remembered device selects the saved character without a picker.
            character_selected: Milestone::CharacterSelected.observed(flags)
                || (self.keeps_sign_in && Milestone::Admitted.observed(flags)),
            admitted: Milestone::Admitted.observed(flags),
            snapshot_committed: Milestone::SnapshotCommitted.observed(flags),
            move_replies: receipt.map_or_else(MoveReplies::default, |receipt| {
                let (count, accepted_move) = receipt.accepted_move();
                MoveReplies {
                    count,
                    accepted_move,
                }
            }),
            logged_out: Milestone::LoggedOut.observed(flags),
            surveyed: self.survey.as_ref().is_some_and(survey::Survey::done),
            restoring: self.survey.as_ref().is_some_and(survey::Survey::restoring),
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
                    // The question that the button opens is not on screen yet: an Escape now
                    // would close it unanswered.
                    self.escaped = Some(Instant::now());
                }
                Ok(None)
            }
            Transition::Move(direction) => {
                let direction = match direction {
                    0 => StepDir::North,
                    1 => StepDir::East,
                    2 => StepDir::South,
                    _ => StepDir::West,
                };
                if let Some(play) = owner.play.as_mut() {
                    let press = play.view.press_step(direction);
                    self.driver.moved(press);
                }
                Ok(None)
            }
            Transition::StepOk { index, kind } => {
                if let (StepKind::MoveOneTile, Some(receipt)) = (kind, receipt) {
                    self.report(Event::MoveAccepted { receipt })?;
                }
                self.finish_survey()?;
                if !self.leaving {
                    self.report(Event::StepOk { index, step: kind })?;
                }
                Ok(None)
            }
            Transition::Failed {
                index,
                kind,
                reason,
            } => {
                self.finish_survey()?;
                if self.leaving {
                    return Ok(Some(Status::Failed));
                }
                let class = (reason == "admission_failed")
                    .then(|| self.trace.admission_failure())
                    .flatten();
                self.report(match kind {
                    Some(step) => Event::StepFailed {
                        index,
                        step,
                        reason,
                        class,
                    },
                    None => Event::ScenarioFailed { reason, class },
                })?;
                // A character left in the world blocks the next run until its session expires.
                if owner.play.is_none() || kind == Some(StepKind::Logout) {
                    return Ok(Some(Status::Failed));
                }
                self.leaving = true;
                self.driver = Driver::logout(Instant::now());
                Ok(None)
            }
            Transition::Finished if self.leaving => Ok(Some(Status::Failed)),
            Transition::Finished if self.broken => {
                self.report(Event::ScenarioFailed {
                    reason: "survey_found_broken_checks",
                    class: None,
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
    titles: Widgets<'w, 's, TitleButton>,
    directory: Option<Res<'w, PickerState>>,
    guard: ModalGuard<'w, 's>,
    screen: survey::Screen<'w, 's>,
    sights: survey::Sights<'w, 's>,
    windows: Query<'w, 's, Entity, With<PrimaryWindow>>,
    keys: MessageWriter<'w, KeyboardInput>,
    focus: Option<Res<'w, InputFocus>>,
    editors: Query<'w, 's, Option<&'static ChatComposer>, With<EditableText>>,
}

/// Quick login restores the last Channel without the chooser, which may not be the requested one.
fn entered_another_channel(requested: Option<&str>, entered: Option<[u8; 16]>) -> bool {
    requested.is_some_and(|channel| {
        oteryn_platform_client::native_login::parse_uuid_v7(channel) != entered
    })
}

#[cfg(test)]
#[test]
fn automation_rejects_a_quick_login_into_another_channel() {
    let requested = "01890a5d-ac96-774b-bcce-b302099a8057";
    let entered = oteryn_platform_client::native_login::parse_uuid_v7(requested);
    assert!(entered.is_some());
    assert!(!entered_another_channel(Some(requested), entered));
    assert!(entered_another_channel(Some(requested), Some([7; 16])));
    assert!(!entered_another_channel(None, Some([7; 16])));
}

impl Controls<'_, '_> {
    fn available(&self, controls: impl Iterator<Item = Entity>) -> Option<Entity> {
        controls
            .into_iter()
            .find(|&entity| self.guard.allows(entity))
    }

    /// Whether a text field has the keyboard, and whether it is the one of the chat.
    fn editor(&self) -> Option<bool> {
        let focused = self.focus.as_ref()?.get()?;
        self.editors.get(focused).ok().map(|chat| chat.is_some())
    }
}

fn drive(
    mut commands: Commands,
    mut runner: NonSendMut<Runner>,
    mut owner: NonSendMut<HostOwner>,
    mut controls: Controls,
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
    // Not for the logout of a failed run: that one must still take the character out.
    if !runner.leaving
        && let Some(play) = owner.play.as_ref()
        && entered_another_channel(runner.channel.as_deref(), play.link.social_channels().0)
    {
        failure = Some("entered_another_channel");
    }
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
                let step = controls
                    .directory
                    .as_deref()
                    .and_then(|state| state.directory_step(request.id, world, channel));
                if let Some(step) = step {
                    let target = controls.available(controls.picker.iter().filter_map(
                        |(entity, control)| {
                            (control.request_id == request.id && control.id == step)
                                .then_some(entity)
                        },
                    ));
                    if step == "selection.next" {
                        targets[Input::ChooseRoute as usize] = target;
                    } else if let Some(entity) = target {
                        commands.trigger(Activate { entity });
                    }
                }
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
    if runner.driver.logging_out()
        && targets[Input::RequestLogout as usize].is_none()
        && targets[Input::ConfirmLogout as usize].is_none()
        && runner
            .escaped
            .is_none_or(|last| last.elapsed() >= survey::SETTLE)
    {
        // A window left open covers the logout button; the player closes it with Escape.
        survey::press_escape(&mut owner, &mut controls);
        runner.escaped = Some(Instant::now());
    }
    if runner.driver.surveying() {
        let mut survey = runner
            .survey
            .take()
            .unwrap_or_else(|| survey::Survey::new(&controls));
        survey.advance(Instant::now(), &mut owner, &mut controls, &mut commands);
        runner.survey = Some(survey);
    }
    let status = match runner.advance(&targets, failure, &mut owner, &mut commands) {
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
