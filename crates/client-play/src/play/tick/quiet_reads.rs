//! State the server does not push is read again from time to time. The session sends one command
//! at a time, so a step of the player would wait for the answer to such a read. While the player
//! walks, a read goes only right after a step was answered, when its own answer still comes
//! before the next step is due.
use super::super::{
    PlayLink, PlayView,
    mailbox::{Mailbox, lock},
};
use std::time::{Duration, Instant};

/// The answer time assumed before the first one was measured.
const ANSWER: Duration = Duration::from_millis(150);

/// A long walk without room for a read still lets one through this often.
const STARVED: Duration = Duration::from_secs(8);

/// A player who turns to another key stands for a moment; the walk goes on.
const PAUSE: Duration = Duration::from_millis(300);

#[derive(Debug, Default)]
pub(in crate::play) struct QuietReads {
    walking: bool,
    /// Since when the walk needs the link for its next step.
    held_since: Option<Instant>,
    /// The read of this gap between two steps is on its way: a second one would not fit in.
    spent: bool,
}

impl QuietReads {
    pub(in crate::play) fn hold(&mut self, walking: bool, hold: bool, now: Instant) {
        self.walking = walking;
        self.held_since = hold.then(|| self.held_since.unwrap_or(now));
        if hold || !walking {
            self.spent = false;
        }
    }

    fn open(&self, now: Instant) -> bool {
        self.held_since.map_or(!self.spent, |since| {
            now.saturating_duration_since(since) >= STARVED
        })
    }

    fn take(&mut self, now: Instant) -> bool {
        let open = self.open(now);
        if open {
            self.held_since = self.held_since.map(|_| now);
            self.spent = self.walking;
        }
        open
    }
}

impl Mailbox {
    /// Whether a waiting read may go now, ahead of the player's next step.
    pub(in crate::play) fn reads_may_go(&self) -> bool {
        self.quiet_reads.open(Instant::now())
    }

    /// The same for a read that then goes.
    pub(in crate::play) fn take_quiet_read(&mut self) -> bool {
        self.quiet_reads.take(Instant::now())
    }
}

impl PlayLink {
    /// Whether a read nobody waits for may go now, ahead of the player's next step.
    pub fn quiet_read(&self) -> bool {
        lock(&self.mailbox).take_quiet_read()
    }
    /// A step was answered and the next one is not due yet.
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_gap_between_steps(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.quiet_reads.hold(false, false, Instant::now());
        mailbox.quiet_reads.hold(true, false, Instant::now());
    }
}

impl PlayView {
    pub(crate) fn hold_quiet_reads(&self, link: &PlayLink, now: Instant) {
        let mut mailbox = lock(&link.mailbox);
        let answer = mailbox.command_latency.map_or(ANSWER, |(_, time)| time);
        let (walking, hold) = self.walk_needs_the_link(now, answer);
        mailbox.quiet_reads.hold(walking, hold, now);
    }

    /// Whether the player walks, and whether a read sent now would delay the next step.
    fn walk_needs_the_link(&self, now: Instant, answer: Duration) -> (bool, bool) {
        let left = self.walk.map_or(Duration::ZERO, |(_, start)| {
            self.steps
                .wait
                .saturating_sub(now.saturating_duration_since(start))
        });
        let walking = self.in_flight
            || self.steps.wanted.is_some()
            || self.steps.held.direction(true, true).is_some()
            || !left.is_zero();
        let stopped_now = self.walk.is_some_and(|(_, start)| {
            now.saturating_duration_since(start) < self.steps.wait + PAUSE
        });
        let walking = walking || stopped_now;
        (
            walking,
            walking && (self.in_flight || left < answer.saturating_mul(2)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_waits_for_the_walk_but_not_for_ever() {
        let start = Instant::now();
        let mut reads = QuietReads::default();
        assert!(reads.take(start));
        assert!(reads.take(start), "nobody walks");
        reads.hold(true, true, start);
        let later = start + Duration::from_secs(5);
        reads.hold(true, true, later);
        assert!(!reads.take(later));
        let starved = start + STARVED;
        assert!(reads.take(starved));
        assert!(!reads.take(starved));
        reads.hold(false, false, starved);
        assert!(reads.take(starved));
    }

    #[test]
    fn one_read_goes_between_two_steps() {
        let now = Instant::now();
        let mut reads = QuietReads::default();
        reads.hold(true, false, now);
        assert!(reads.take(now));
        reads.hold(true, false, now);
        assert!(!reads.take(now), "a second read delays the next step");
        reads.hold(true, true, now);
        assert!(!reads.take(now));
        reads.hold(true, false, now);
        assert!(reads.take(now), "the gap after the next step");
    }
}
