use super::runtime_status::workers::{self, Worker};
use oteryn_error_codes::{Level, Span};
use std::time::Duration;

oteryn_error_codes::error_kinds! {
    /// A bounded scheduler pass could not complete and will be retried.
    pub(super) enum SchedulerErrorKind {
        JobFailed = (2015, "SCHEDULER_JOB_FAILED", InternalUnavailable, Retryable),
    }
}

pub(super) fn job(level: Level, name: &'static str) -> Span {
    super::serve::install_error_sink();
    let mut span = Span::start(level, "scheduler", "job", None);
    span.field("name", name);
    span
}

pub(in crate::node) struct Pass {
    worker: Worker,
    delay: Option<Duration>,
    pub(in crate::node) span: Span,
}

pub(in crate::node) fn pass(worker: Worker, name: &'static str, delay: Option<Duration>) -> Pass {
    workers::begin(worker);
    let level = match worker {
        Worker::Guild | Worker::HouseRent | Worker::Market => Level::Info,
        _ => Level::Debug,
    };
    let mut span = job(level, name);
    span.set_outcome("cancelled");
    Pass {
        worker,
        delay,
        span,
    }
}

impl Pass {
    pub(in crate::node) fn finish_after(mut self, success: bool, delay: Duration) {
        self.delay = Some(delay);
        self.finish(success);
    }

    pub(in crate::node) fn finish(mut self, success: bool) {
        let error = (!success).then(|| SchedulerErrorKind::JobFailed.code());
        if let Some(code) = error {
            self.span.set_outcome("retry");
            self.span.set_code(code);
        } else {
            self.span.set_outcome("ok");
        }
        workers::complete(self.worker, self.delay, error.map(|code| code.number));
    }
}
