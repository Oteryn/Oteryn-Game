//! One process-local boot report. Its rows come from the fixed boot stages.

use super::serve::{BootError, PROCESS, emit};
use oteryn_error_codes::{ErrorCode, FieldValue, Level, Line, unix_ms};
use serde::Serialize;
use std::{
    sync::{Mutex, OnceLock},
    time::Instant,
};

macro_rules! steps {
    ($($name:ident => $label:literal),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(super) enum Step { $($name),+ }
        const NAMES: &[&str] = &[$($label),+];
    };
}

steps! {
    Configuration => "configuration",
    NpcCatalogue => "npc_catalogue",
    Bundle => "bundle",
    Database => "database",
    Platform => "platform_clients",
    Registration => "registration",
    ServingConfig => "serving_configuration",
    Staff => "staff trust configuration",
    Custody => "source_custody",
    CustodyRead => "read",
    Initialize => "initialize",
    CustodyClaim => "custody claim",
    Descriptor => "descriptor",
    Retained => "retained publication slots",
    CharacterFence => "character_fence",
    CharacterAuthority => "character authority open",
    Enforcement => "enforcement store configuration",
    Assignment => "assignment",
    Reset => "reset_recovery",
    ResetRecord => "World reset record",
    NpcBinding => "npc_binding",
    Channel => "channel",
    Activation => "content_activation",
    WorldChanges => "world_changes",
    Maps => "maps",
    Items => "items",
    Houses => "houses",
    Quests => "quests",
    Npcs => "npcs",
    Spawns => "spawns",
    Monsters => "monsters",
    Raids => "raids",
    Bind => "bind",
    Readiness => "readiness",
    Schedulers => "schedulers",
}

impl Step {
    pub(super) fn name(self) -> &'static str {
        NAMES[self as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Pending,
    Running,
    Ok,
    Retry,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Booting,
    Ready,
    Failed,
    Cancelled,
}

#[derive(Clone, Serialize)]
struct Row {
    name: &'static str,
    status: Status,
    started_at_ms: Option<u64>,
    duration_ms: Option<u64>,
    retry_count: u32,
    error_code: Option<String>,
    loaded: Option<u64>,
    #[serde(skip)]
    timer: Option<Instant>,
}

#[derive(Clone, Serialize)]
pub(super) struct Report {
    state: State,
    build_id: String,
    content_revision: Option<String>,
    error_code: Option<String>,
    steps: Vec<Row>,
}

impl Report {
    fn new() -> Self {
        Self {
            state: State::Booting,
            build_id: oteryn_error_codes::build_id(env!("CARGO_PKG_VERSION")),
            content_revision: None,
            error_code: None,
            steps: NAMES
                .iter()
                .map(|&name| Row {
                    name,
                    status: Status::Pending,
                    started_at_ms: None,
                    duration_ms: None,
                    retry_count: 0,
                    error_code: None,
                    loaded: None,
                    timer: None,
                })
                .collect(),
        }
    }

    fn start(&mut self, step: Step) {
        let row = &mut self.steps[step as usize];
        row.started_at_ms.get_or_insert_with(unix_ms);
        row.timer.get_or_insert_with(Instant::now);
        row.status = Status::Running;
    }

    fn update(&mut self, step: Step, status: Status, code: Option<ErrorCode>, loaded: Option<u64>) {
        let row = &mut self.steps[step as usize];
        row.status = status;
        row.duration_ms = row.timer.map(elapsed_ms);
        if loaded.is_some() {
            row.loaded = loaded;
        }
        if let Some(code) = code {
            row.error_code = Some(code_text(code));
        }
        if status == Status::Retry {
            row.retry_count = row.retry_count.saturating_add(1);
        }
    }

    fn finish(&mut self, result: &Result<(), BootError>) -> Vec<&'static str> {
        let mut failed = Vec::new();
        match result {
            Err(error) if self.state != State::Ready => {
                self.state = State::Failed;
                let code = code_text(error.code());
                self.error_code = Some(code.clone());
                for row in &mut self.steps {
                    if matches!(row.status, Status::Running | Status::Retry) {
                        row.status = Status::Failed;
                        row.duration_ms = row.timer.map(elapsed_ms);
                        row.error_code = Some(code.clone());
                        failed.push(row.name);
                    }
                }
            }
            Ok(()) if self.state == State::Booting => {
                self.state = State::Cancelled;
            }
            _ => {}
        }
        failed
    }
}

fn code_text(code: ErrorCode) -> String {
    format!("E{:04}", code.number)
}

fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

static REPORT: OnceLock<Mutex<Report>> = OnceLock::new();

fn report() -> std::sync::MutexGuard<'static, Report> {
    REPORT
        .get_or_init(|| Mutex::new(Report::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

pub(super) fn snapshot() -> Report {
    let mut snapshot = report().clone();
    for row in &mut snapshot.steps {
        if matches!(row.status, Status::Running | Status::Retry) {
            row.duration_ms = row.timer.map(elapsed_ms);
        }
    }
    snapshot
}

pub(super) fn start(step: Step) {
    report().start(step);
}

pub(super) fn revision(revision: &str) {
    report().content_revision = Some(revision.to_owned());
}

pub(super) fn loaded(step: Step, count: usize) {
    report().update(step, Status::Ok, None, Some(count as u64));
}

pub(super) fn ok(step: Step) {
    report().update(step, Status::Ok, None, None);
}

pub(super) fn complete<T>(step: Step, result: Result<T, BootError>) -> Result<T, BootError> {
    match &result {
        Ok(_) => ok(step),
        Err(error) => failed(step, error.code()),
    }
    result
}

pub(super) fn failed(step: Step, code: ErrorCode) {
    report().update(step, Status::Failed, Some(code), None);
    log(step.name(), "boot_step_failed", code);
}

pub(super) fn retry(step: Step, code: ErrorCode) {
    report().update(step, Status::Retry, Some(code), None);
    log(step.name(), "boot_step_retry", code);
}

fn log(step: &'static str, event: &'static str, code: ErrorCode) {
    emit(
        PROCESS,
        &Line::new(Level::Warn, "node", event)
            .code(code)
            .field("step", FieldValue::Token(step)),
    );
}

pub(super) fn ready() {
    report().state = State::Ready;
}

pub(super) fn finish(result: &Result<(), BootError>) {
    let failed = report().finish(result);
    if let Err(error) = result {
        for name in failed {
            log(name, "boot_step_failed", error.code());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::serve::BootErrorKind;

    #[test]
    fn boot_report_records_ok_retry_and_failed_steps() {
        let mut report = Report::new();
        let step = Step::CustodyClaim;
        let code = BootErrorKind::SourceCustodyFailed.code();
        assert!(report.steps[step as usize].status == Status::Pending);
        report.start(step);
        assert!(report.steps[step as usize].status == Status::Running);
        report.update(step, Status::Retry, Some(code), None);
        assert!(report.steps[step as usize].status == Status::Retry);
        report.start(step);
        report.update(step, Status::Ok, None, None);
        let row = &report.steps[step as usize];
        assert!(row.status == Status::Ok);
        assert_eq!(row.retry_count, 1);
        assert_eq!(row.error_code.as_deref(), Some("E2004"));
        assert!(row.started_at_ms.is_some());
        assert!(row.duration_ms.is_some());

        report.start(Step::Readiness);
        assert_eq!(
            report.finish(&Err(BootError::Readiness("publication"))),
            ["readiness"]
        );
        assert!(report.state == State::Failed);
        assert!(report.steps[Step::Readiness as usize].status == Status::Failed);
        assert_eq!(
            report.steps[Step::Readiness as usize].error_code.as_deref(),
            Some("E2008")
        );
    }
}
