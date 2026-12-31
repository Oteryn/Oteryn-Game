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
    held_since: Option<Instant>,
}

impl QuietReads {
    pub(in crate::play) fn hold(&mut self, hold: bool, now: Instant) {
        self.held_since = hold.then(|| self.held_since.unwrap_or(now));
    }

    fn allowed(&mut self, now: Instant) -> bool {
        let Some(since) = self.held_since else {
            return true;
        };
        let starved = now.saturating_duration_since(since) >= STARVED;
        if starved {
            self.held_since = Some(now);
        }
        starved
    }
}

impl Mailbox {
    /// Whether the session task may send a waiting read now, ahead of the player's next step.
    pub(in crate::play) fn reads_may_go(&mut self) -> bool {
        self.quiet_reads.allowed(Instant::now())
    }
}

impl PlayLink {
    /// Whether a read nobody waits for may go now, ahead of the player's next step.
    pub fn quiet_read(&self) -> bool {
        lock(&self.mailbox).quiet_reads.allowed(Instant::now())
    }
}

impl PlayView {
    pub(crate) fn hold_quiet_reads(&self, link: &PlayLink, now: Instant) {
        let mut mailbox = lock(&link.mailbox);
        let answer = mailbox.command_latency.map_or(ANSWER, |(_, time)| time);
        let hold = self.walk_needs_the_link(now, answer);
        mailbox.quiet_reads.hold(hold, now);
    }

    fn walk_needs_the_link(&self, now: Instant, answer: Duration) -> bool {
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
        (walking || stopped_now) && (self.in_flight || left < answer.saturating_mul(2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_waits_for_the_walk_but_not_for_ever() {
        let start = Instant::now();
        let mut reads = QuietReads::default();
        assert!(reads.allowed(start));
        reads.hold(true, start);
        let later = start + Duration::from_secs(5);
        reads.hold(true, later);
        assert!(!reads.allowed(later));
        let starved = start + STARVED;
        assert!(reads.allowed(starved));
        assert!(!reads.allowed(starved));
        reads.hold(false, starved);
        assert!(reads.allowed(starved));
    }
}
