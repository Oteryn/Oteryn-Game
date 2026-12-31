//! One process-local boot report. Its rows come from the fixed boot stages.

use super::serve::{BOOT_TRACE, BootError, PROCESS, emit};
use oteryn_error_codes::{ErrorCode, FieldValue, Level, Line, unix_ms};
use serde::Serialize;
use std::{
    collections::VecDeque,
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
    /// The Channel that ran this step last, when several boot.
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<String>,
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
struct Failure {
    step: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<String>,
    at_ms: u64,
    code: String,
}

const MAX_FAILURES: usize = 32;

#[derive(Clone, Serialize)]
pub(super) struct Report {
    state: State,
    build_id: String,
    content_revision: Option<String>,
    error_code: Option<String>,
    steps: Vec<Row>,
    failures: VecDeque<Failure>,
    /// The Channel that boots now, when the node has several.
    #[serde(skip)]
    channel_id: Option<String>,
}

impl Report {
    fn new() -> Self {
        Self {
            state: State::Booting,
            build_id: oteryn_error_codes::build_id(env!("CARGO_PKG_VERSION")),
            content_revision: None,
            error_code: None,
            failures: VecDeque::with_capacity(MAX_FAILURES),
            channel_id: None,
            steps: NAMES
                .iter()
                .map(|&name| Row {
                    name,
                    channel_id: None,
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

    fn channel_text(&self) -> Option<String> {
        self.channel_id.as_ref().map(|id| format!("channel={id}"))
    }

    fn start(&mut self, step: Step) {
        let row = &mut self.steps[step as usize];
        if row.channel_id != self.channel_id {
            row.channel_id.clone_from(&self.channel_id);
            row.timer = None;
        }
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
        if let Some(code) = code {
            self.record_failure(step.name(), code);
        }
    }

    fn record_failure(&mut self, step: &'static str, code: ErrorCode) {
        if self.failures.len() == MAX_FAILURES {
            self.failures.pop_front();
        }
        self.failures.push_back(Failure {
            step,
            channel_id: self.channel_id.clone(),
            at_ms: unix_ms(),
            code: code_text(code),
        });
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
                for &step in &failed {
                    self.record_failure(step, error.code());
                }
            }
            Ok(()) if self.state == State::Booting => {
                self.state = State::Cancelled;
                for row in &mut self.steps {
                    row.duration_ms = row.timer.map(elapsed_ms);
                }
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
        if snapshot.state == State::Booting && row.status == Status::Running {
            row.duration_ms = row.timer.map(elapsed_ms);
        }
    }
    snapshot
}

pub(super) fn start(step: Step) {
    report().start(step);
}

/// Names the Channel of the steps that follow. A node with one Channel never calls this.
pub(super) fn channel(channel_id: Option<String>) {
    report().channel_id = channel_id;
}

pub(super) fn revision(revision: &str) {
    report().content_revision = Some(revision.to_owned());
}

pub(super) fn loaded(step: Step, count: usize) {
    completed(step, Some(count as u64));
}

pub(super) fn ok(step: Step) {
    completed(step, None);
}

fn completed(step: Step, loaded: Option<u64>) {
    let (duration, channel) = {
        let mut report = report();
        report.update(step, Status::Ok, None, loaded);
        (
            report.steps[step as usize].duration_ms,
            report.channel_text(),
        )
    };
    if let Some(ms) = duration {
        let mut line = Line::new(Level::Info, "node", "boot_stage")
            .field("stage", FieldValue::Token(step.name()))
            .field("ms", FieldValue::U64(ms));
        line.trace = BOOT_TRACE.get().map(String::as_str);
        line.detail = channel.as_deref();
        emit(PROCESS, &line);
    }
}

pub(super) fn complete<T>(step: Step, result: Result<T, BootError>) -> Result<T, BootError> {
    match &result {
        Ok(_) => ok(step),
        Err(error) => failed(step, error.code()),
    }
    result
}

/// A boot refusal with the text of the loader that caused it, such as the broken file's name.
#[derive(Debug)]
pub(super) struct Refusal {
    error: BootError,
    detail: Option<String>,
}

impl Refusal {
    /// Refuse content activation of `what`, keeping the loader's own error text.
    pub(super) fn content(what: &'static str, detail: impl std::fmt::Display) -> Self {
        Self {
            error: BootError::ContentActivation(what),
            detail: Some(format!("{what}: {detail}")),
        }
    }
}

impl From<BootError> for Refusal {
    fn from(error: BootError) -> Self {
        Self {
            error,
            detail: None,
        }
    }
}

impl From<Refusal> for BootError {
    fn from(refusal: Refusal) -> Self {
        refusal.error
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(formatter)
    }
}

/// Like [`complete`], logging the refusal's detail.
pub(super) fn complete_detailed<T>(step: Step, result: Result<T, Refusal>) -> Result<T, BootError> {
    match result {
        Ok(value) => {
            ok(step);
            Ok(value)
        }
        Err(Refusal { error, detail }) => {
            failed_detail(step, error.code(), detail.as_deref());
            Err(error)
        }
    }
}

pub(super) fn failed(step: Step, code: ErrorCode) {
    failed_detail(step, code, None);
}

pub(super) fn failed_detail(step: Step, code: ErrorCode, detail: Option<&str>) {
    report().update(step, Status::Failed, Some(code), None);
    log(step.name(), "boot_step_failed", code, detail);
}

pub(super) fn retry(step: Step, code: ErrorCode) {
    retry_detail(step, code, None);
}

pub(super) fn retry_detail(step: Step, code: ErrorCode, detail: Option<&str>) {
    report().update(step, Status::Retry, Some(code), None);
    log(step.name(), "boot_step_retry", code, detail);
}

fn log(step: &'static str, event: &'static str, code: ErrorCode, detail: Option<&str>) {
    let channel = report().channel_text();
    let mut line = Line::new(Level::Warn, "node", event)
        .code(code)
        .field("step", FieldValue::Token(step));
    line.trace = BOOT_TRACE.get().map(String::as_str);
    line.detail = detail.or(channel.as_deref());
    emit(PROCESS, &line);
}

pub(super) fn log_completed_stages() {
    let snapshot = snapshot();
    for step in [
        Step::Configuration,
        Step::Bundle,
        Step::Database,
        Step::Activation,
        Step::Maps,
        Step::Spawns,
        Step::Bind,
    ] {
        let row = &snapshot.steps[step as usize];
        if let (Status::Ok, Some(duration)) = (row.status, row.duration_ms) {
            let mut line = Line::new(Level::Info, "node", "boot_stage")
                .field("stage", FieldValue::Token(step.name()))
                .field("ms", FieldValue::U64(duration));
            line.trace = BOOT_TRACE.get().map(String::as_str);
            emit(PROCESS, &line);
        }
    }
}

pub(super) fn ready() {
    report().state = State::Ready;
}

pub(super) fn finish(result: &Result<(), BootError>) {
    let failed = report().finish(result);
    if let Err(error) = result {
        for name in failed {
            log(name, "boot_step_failed", error.code(), None);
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
        assert_eq!(report.failures[0].code, "E2004");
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

    #[test]
    fn boot_report_names_a_channel_only_when_several_boot() -> serde_json::Result<()> {
        let mut report = Report::new();
        report.start(Step::Maps);
        report.update(Step::Maps, Status::Ok, None, Some(1));
        let one = serde_json::to_string(&report)?;
        assert!(!one.contains("channel_id"), "{one}");

        report.channel_id = Some("second".into());
        report.start(Step::Maps);
        let code = BootErrorKind::ReadinessFailed.code();
        report.update(Step::Maps, Status::Failed, Some(code), None);
        let several = serde_json::to_value(&report)?;
        assert_eq!(
            several["steps"][Step::Maps as usize]["channel_id"],
            "second"
        );
        assert_eq!(several["failures"][0]["channel_id"], "second");
        assert!(
            several["steps"][Step::Bind as usize]
                .get("channel_id")
                .is_none()
        );
        Ok(())
    }
}
