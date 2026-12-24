//! How long the supervision tick may show a World occurrence without the database.
use crate::durability::world_event::creature_cycle::Look;
use std::time::{Duration, Instant};

/// The tick reads what a poll would do and polls only when something is due. On by
/// default; `0` polls on every tick.
const READ_FIRST_ENV: &str = "OTERYN_WORLD_POLLS_READ_FIRST";

/// Read once and fixed for the process.
pub(super) fn reads_first() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| switch(std::env::var_os(READ_FIRST_ENV).as_deref()))
}

fn switch(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|value| value != "0")
}

/// What one Channel shows of an occurrence, and when it must look again.
pub(super) struct Watch<P> {
    shown: Option<P>,
    /// The last quiet look: when, for how long, and the local fact it answered.
    quiet: Option<(Instant, Duration, Option<i64>)>,
}

impl<P: Copy> Watch<P> {
    pub(super) const fn new() -> Self {
        Self {
            shown: None,
            quiet: None,
        }
    }

    /// Whether the last look still answers for `local`, a fact of this Channel's memory
    /// that the poll takes into account.
    pub(super) fn holds(&self, now: Instant, local: Option<i64>) -> bool {
        self.quiet.is_some_and(|(at, next, answered)| {
            answered == local && now.saturating_duration_since(at) < next
        })
    }

    /// Take a look; whether the poll is needed. A look that failed proves nothing.
    pub(super) fn take<E>(
        &mut self,
        now: Instant,
        local: Option<i64>,
        look: Result<Look<P>, E>,
    ) -> bool {
        let Ok(Look::Quiet { shown, next }) = look else {
            self.quiet = None;
            return true;
        };
        self.shown = shown;
        self.quiet = Some((now, next, local));
        false
    }

    /// The answer of the poll. The next tick looks again.
    pub(super) fn polled(&mut self, shown: Option<P>) {
        self.shown = shown;
        self.quiet = None;
    }

    pub(super) const fn shown(&self) -> Option<P> {
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn quiet(shown: u8, next: Duration) -> Result<Look<u8>, ()> {
        Ok(Look::Quiet {
            shown: Some(shown),
            next,
        })
    }

    #[test]
    fn a_quiet_look_holds_until_its_time_or_a_local_change() {
        let start = Instant::now();
        let mut watch = Watch::new();
        assert!(!watch.holds(start, None), "nothing is known at the start");
        assert!(!watch.take(start, None, quiet(7, SECOND * 10)));
        assert_eq!(watch.shown(), Some(7));
        assert!(watch.holds(start + SECOND * 9, None));
        assert!(!watch.holds(start + SECOND * 10, None), "the bound");
        assert!(!watch.holds(start + SECOND, Some(3)), "a local change");
    }

    #[test]
    fn a_due_or_failed_look_asks_for_the_poll_and_the_next_tick_looks_again() {
        let start = Instant::now();
        let mut watch = Watch::new();
        assert!(!watch.take(start, None, quiet(7, SECOND * 10)));
        assert!(watch.take(start, None, Ok::<_, ()>(Look::Due)));
        assert!(!watch.holds(start, None));
        assert!(!watch.take(start, None, quiet(7, SECOND * 10)));
        assert!(watch.take(start, None, Err(())));
        assert!(!watch.holds(start, None));
        watch.polled(None);
        assert_eq!(watch.shown(), None);
        assert!(!watch.holds(start, None));
    }

    #[test]
    fn only_an_exact_zero_turns_the_look_off() {
        assert!(switch(None));
        assert!(switch(Some("1".as_ref())));
        assert!(!switch(Some("0".as_ref())));
    }
}
