//! Observe confirmed final blows and assists without replacing a browsed history page.
use super::{Duration, Instant, PlayLink, lock};
use oteryn_client_runtime::cyclopedia_character::kill_credits::PlayerKillCredit;
use oteryn_client_ui::{combat_occurrences::Page, cyclopedia_character::Intent};

#[derive(Default)]
pub(super) struct Tracker {
    last_poll: Option<Instant>,
    waiting: bool,
    high: Option<i64>,
    seen: Vec<[u8; 16]>,
}

impl Tracker {
    pub(super) fn poll(&mut self, now: Instant, link: &PlayLink) -> [bool; 2] {
        let mut mailbox = lock(&link.mailbox);
        let credits = &mailbox.cyclopedia_character.kill_credits;
        if !credits.selected || credits.can_page(Page::Previous) {
            *self = Self::default();
            return [false; 2];
        }
        if !credits.can_page(Page::First) {
            return [false; 2];
        }
        let mut fresh = [false; 2];
        if self.waiting {
            self.waiting = false;
            if let Some(rows) = credits.rows() {
                fresh = self.observe(rows);
            }
        }
        if self
            .last_poll
            .is_none_or(|last| now.saturating_duration_since(last) >= Duration::from_secs(5))
        {
            self.last_poll = Some(now);
            self.waiting = crate::play::feature_0199_cyclopedia_character::input::submit(
                &mut mailbox,
                &link.commands,
                Intent::KillCredits(Page::First),
            );
        }
        fresh
    }
    fn observe(&mut self, rows: &[PlayerKillCredit]) -> [bool; 2] {
        let mut fresh = [false; 2];
        let previous = self.high;
        let mut high = previous.unwrap_or(0);
        for row in rows {
            if previous.is_some_and(|t| row.at_unix_ms >= t) && !self.seen.contains(&row.occurrence)
            {
                fresh[usize::from(!row.final_blow)] = true;
            }
            high = high.max(row.at_unix_ms);
        }
        if previous != Some(high) {
            self.seen.clear();
        }
        for row in rows.iter().filter(|r| r.at_unix_ms == high) {
            if !self.seen.contains(&row.occurrence) {
                self.seen.push(row.occurrence);
            }
        }
        self.high = Some(high);
        fresh
    }
}

#[test]
fn screenshot_credits_baseline_replay_and_assist() {
    let mut t = Tracker::default();
    let row = |id, at, final_blow| PlayerKillCredit {
        occurrence: [id; 16],
        victim: [8; 16],
        at_unix_ms: at,
        final_blow,
    };
    assert_eq!(t.observe(&[row(1, 10, true)]), [false, false]);
    assert_eq!(
        t.observe(&[row(1, 10, true), row(2, 10, false)]),
        [false, true]
    );
    assert_eq!(
        t.observe(&[row(2, 10, false), row(3, 11, true)]),
        [true, false]
    );
    assert_eq!(
        t.observe(&[row(2, 10, false), row(3, 11, true)]),
        [false, false]
    );
}
