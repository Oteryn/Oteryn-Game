use crate::gameplay_transport::host::operator_event;
use std::time::Duration;

/// Which stage of one step took longest. A player sees a step that waits as a stop, and the
/// answer says nothing about the wait.
pub(super) struct SlowestStage {
    now: (&'static str, tokio::time::Instant),
    slowest: (&'static str, Duration),
}

impl Default for SlowestStage {
    fn default() -> Self {
        Self {
            now: ("settle", tokio::time::Instant::now()),
            slowest: ("none", Duration::ZERO),
        }
    }
}

impl SlowestStage {
    pub(super) fn enter(&mut self, stage: &'static str) {
        let at = tokio::time::Instant::now();
        let took = at - self.now.1;
        if took > self.slowest.1 {
            self.slowest = (self.now.0, took);
        }
        self.now = (stage, at);
    }

    /// Names a step whose handling a player notices.
    pub(super) fn report(&mut self, took: Duration, tries: u32) {
        self.enter("done");
        if took >= SLOW_STEP {
            operator_event(&format!(
                "event=step_slow ms={} stage={} stage_ms={} tries={tries}",
                took.as_millis(),
                self.slowest.0,
                self.slowest.1.as_millis(),
            ));
        }
    }
}

const SLOW_STEP: Duration = Duration::from_millis(300);
