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
    let mut span = Span::start(level, "scheduler", "job", None).with_end_level(level);
    span.field("name", name);
    span
}

pub(in crate::node) struct Pass {
    worker: Worker,
    channel: Option<String>,
    delay: Option<Duration>,
    pub(in crate::node) span: Span,
}

pub(in crate::node) fn pass(worker: Worker, name: &'static str, delay: Option<Duration>) -> Pass {
    pass_in(worker, None, name, delay)
}

/// `channel` is given only when several Channels run this worker.
pub(in crate::node) fn pass_in(
    worker: Worker,
    channel: Option<&str>,
    name: &'static str,
    delay: Option<Duration>,
) -> Pass {
    workers::begin(worker, channel);
    let level = match worker {
        Worker::Guild | Worker::HouseRent | Worker::Market => Level::Info,
        _ => Level::Debug,
    };
    let mut span = job(level, name);
    span.set_outcome("cancelled");
    Pass {
        worker,
        channel: channel.map(Into::into),
        delay,
        span,
    }
}

impl Pass {
    pub(in crate::node) fn finish_after(mut self, success: bool, delay: Duration) {
        self.delay = Some(delay);
        self.finish(success);
    }

    /// The work did not get its turn yet and is asked for again. That is no failure.
    pub(in crate::node) fn defer(mut self, delay: Duration) {
        self.span.set_outcome("deferred");
        workers::complete(self.worker, self.channel.as_deref(), Some(delay), None);
    }

    pub(in crate::node) fn finish(mut self, success: bool) {
        let error = (!success).then(|| SchedulerErrorKind::JobFailed.code());
        if let Some(code) = error {
            self.span.set_outcome("retry");
            self.span.set_code(code);
        } else {
            self.span.set_outcome("ok");
        }
        workers::complete(
            self.worker,
            self.channel.as_deref(),
            self.delay,
            error.map(|code| code.number),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_error_codes::{capture, parse_line};

    #[test]
    fn scheduler_debug_pass_logs_only_coded_retry_at_info() -> Result<(), Box<dyn std::error::Error>>
    {
        let success = capture(|| pass(Worker::Journal, "journal_test", None).finish(true));
        assert!(success.is_empty(), "{success:?}");

        let deferred = capture(|| {
            pass(Worker::Journal, "journal_test", None).defer(Duration::from_secs(1));
        });
        assert!(deferred.is_empty(), "{deferred:?}");

        let retry = capture(|| pass(Worker::Journal, "journal_test", None).finish(false));
        let [line] = retry.as_slice() else {
            return Err(format!("expected one scheduler retry, got {retry:?}").into());
        };
        let line = parse_line(line).map_err(|error| format!("{error:?}"))?;
        assert_eq!(line.module, "scheduler");
        assert_eq!(line.event, "job_end");
        assert_eq!(line.level, Level::Warn);
        assert_eq!(line.code, Some(SchedulerErrorKind::JobFailed.code().number));
        assert!(
            line.fields
                .iter()
                .any(|(key, value)| key == "outcome" && value == "retry")
        );
        Ok(())
    }
}
