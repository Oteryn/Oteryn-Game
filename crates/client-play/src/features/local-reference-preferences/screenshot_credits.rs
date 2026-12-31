//! Observe confirmed final blows and assists without replacing a browsed history page.
use super::{Duration, Instant, PlayLink, lock};
use crate::play::feature_0199_cyclopedia_character::input::{kill_credits_queued, submit};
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
        if !credits.selected {
            *self = Self::default();
            return [false; 2];
        }
        // An older page is no news. What was seen before stays the baseline, so a kill made
        // while the player reads the history is still new afterwards.
        if credits.can_page(Page::Previous) {
            self.waiting = false;
            return [false; 2];
        }
        // A queued query has no reply to observe yet, although nothing is pending.
        if !credits.can_page(Page::First) || kill_credits_queued(&mailbox) {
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
            self.waiting = submit(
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

/// A query behind the scope setup or another character read is only queued at first. Its
/// reply is still the baseline, so the next kill is fresh.
#[test]
fn a_queued_query_keeps_its_reply_as_the_baseline() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_character::kill_credits::encode_reply;
    let id = |mark: u8| {
        let mut id = [mark; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    };
    let row = |mark, at_unix_ms| PlayerKillCredit {
        occurrence: id(mark),
        victim: id(9),
        at_unix_ms,
        final_blow: true,
    };
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.cyclopedia_character_initialize(true);
    outbox.kill_credits_initialize(true);
    lock(&link.mailbox).scope_initialize = true;
    let mut tracker = Tracker::default();
    let mut now = Instant::now();
    for _ in 0..3 {
        assert_eq!(tracker.poll(now, &link), [false; 2]);
    }
    assert!(commands.try_recv().is_err(), "sent before the scope");
    assert!(kill_credits_queued(&lock(&link.mailbox)), "not queued");
    lock(&link.mailbox).scope_initialize = false;
    let old = row(1, 1_700_000_000_000);
    let new = row(2, 1_700_000_060_000);
    for (rows, fresh) in [(vec![old], [false; 2]), (vec![new, old], [true, false])] {
        outbox.poll_cyclopedia_command(&mut commands)?;
        assert_eq!(tracker.poll(now, &link), [false; 2]);
        outbox.cyclopedia_character_result(&oteryn_session::GatedCommandResult {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 1,
            payload: encode_reply(&rows).ok_or("credits")?,
        });
        now += Duration::from_secs(6);
        assert_eq!(tracker.poll(now, &link), fresh);
    }
    Ok(())
}

/// A kill made while the player reads an older page still gets its screenshot afterwards.
#[test]
fn reading_the_kill_history_loses_no_new_kill() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_character::kill_credits::encode_reply;
    let row = |mark: u8| {
        let mut occurrence = [mark; 16];
        occurrence[6] = 0x70;
        occurrence[8] = 0x80;
        PlayerKillCredit {
            occurrence,
            victim: occurrence,
            at_unix_ms: 1_700_000_000_000 + i64::from(mark) * 1_000,
            final_blow: true,
        }
    };
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.cyclopedia_character_initialize(true);
    outbox.kill_credits_initialize(true);
    let mut tracker = Tracker::default();
    let mut now = Instant::now();
    let mut answer = |rows: &[PlayerKillCredit]| -> Result<(), Box<dyn std::error::Error>> {
        outbox.poll_cyclopedia_command(&mut commands)?;
        outbox.cyclopedia_character_result(&oteryn_session::GatedCommandResult {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 1,
            payload: encode_reply(rows).ok_or("credits")?,
        });
        Ok(())
    };
    // Two rows make a full page, so an older one exists.
    lock(&link.mailbox).cyclopedia_character.limit = 2;
    let page = [row(9), row(8)];
    assert_eq!(tracker.poll(now, &link), [false; 2]);
    answer(&page)?;
    assert_eq!(tracker.poll(now, &link), [false; 2], "the baseline");
    let ask = |page| {
        submit(
            &mut lock(&link.mailbox),
            &link.commands,
            Intent::KillCredits(page),
        )
    };
    assert!(ask(Page::Next));
    answer(&[row(7)])?;
    now += Duration::from_secs(6);
    assert_eq!(tracker.poll(now, &link), [false; 2], "an older page");
    assert!(ask(Page::First));
    let newer = [row(10), row(9)];
    answer(&newer)?;
    let mut fresh = tracker.poll(now, &link);
    if fresh == [false; 2] {
        answer(&newer)?;
        now += Duration::from_secs(6);
        fresh = tracker.poll(now, &link);
    }
    assert_eq!(fresh, [true, false]);
    Ok(())
}
