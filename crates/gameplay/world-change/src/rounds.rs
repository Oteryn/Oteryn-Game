//! Timed, world-shared event rounds. The durable caller serializes credit and
//! supplies the occurrence's authoritative clock and committed totals.
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Raid {
    pub key: String,
    pub boss: String,
    pub interval_seconds: i64,
    tick_sample: [u32; 2],
    boss_sample: [u32; 2],
    sources: Vec<String>,
}

impl Raid {
    fn valid(&self) -> bool {
        self.interval_seconds > 0
            && !self.key.is_empty()
            && !self.boss.is_empty()
            && !self.sources.is_empty()
            && [self.tick_sample, self.boss_sample]
                .iter()
                .all(|[hits, total]| *hits > 0 && hits <= total)
    }

    // The source records observations, not official odds. Sample the published
    // frequencies once per World and slot, including on scheduler retries.
    pub fn draw(&self, world: &[u8], slot: i64) -> Option<bool> {
        use sha2::{Digest, Sha256};
        let digest = Sha256::new()
            .chain_update(self.key.as_bytes())
            .chain_update(world)
            .chain_update(slot.to_be_bytes())
            .finalize();
        let hits = |index: usize, [wins, total]: [u32; 2]| {
            let draw = u32::from_be_bytes([
                digest[index],
                digest[index + 1],
                digest[index + 2],
                digest[index + 3],
            ]);
            ((u64::from(draw) * u64::from(total)) >> 32) < u64::from(wins)
        };
        hits(0, self.tick_sample).then(|| hits(4, self.boss_sample))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub key: String,
    pub start_month: i32,
    pub start_day: i32,
    pub round_seconds: i64,
    pub wave_seconds: i64,
    pub raid: Raid,
    pub goal: i32,
    pub subjects: Vec<Subject>,
    pub bonus_seconds: i64,
    pub experience_percent: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    pub item: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Upcoming,
    Round(u16),
    Succeeded,
    Failed,
}

impl Series {
    pub fn rounds(&self) -> u16 {
        self.subjects.len() as u16
    }

    pub fn end(&self, start: i64) -> i64 {
        start + self.round_seconds * i64::from(self.rounds())
    }

    pub fn closed(&self, start: i64, now: i64) -> u16 {
        (now.saturating_sub(start) / self.round_seconds).clamp(0, i64::from(self.rounds())) as u16
    }

    pub fn phase(&self, start: i64, now: i64, completed: u16) -> Phase {
        if now < start {
            Phase::Upcoming
        } else if completed < self.closed(start, now) {
            Phase::Failed
        } else if now < self.end(start) {
            Phase::Round(self.closed(start, now))
        } else if completed == self.rounds() {
            Phase::Succeeded
        } else {
            Phase::Failed
        }
    }

    pub fn credit(&self, round: u16, subject: &str, count: i32, amount: i32) -> Option<i32> {
        let total = count.checked_add(amount)?;
        (self.subjects.get(usize::from(round))?.item == subject
            && count >= 0
            && amount > 0
            && total <= self.goal)
            .then_some(total)
    }

    pub fn wave_due(&self, start: i64, now: i64, previous: Option<i64>) -> bool {
        // This is the calendar window only. The durable caller verifies the
        // world's completed rounds before admitting a firing.
        if now < start || now >= self.end(start) {
            return false;
        }
        let opened = start + i64::from(self.closed(start, now)) * self.round_seconds;
        now < opened + self.wave_seconds && previous.is_none_or(|last| last < opened)
    }

    pub fn raid_slot(&self, world: &[u8], start: i64, boot: i64, now: i64) -> Option<(i64, bool)> {
        if now < boot || now < start || now >= self.end(start) {
            return None;
        }
        let phase = self.closed(start, now);
        if phase > 0 && self.wave_due(start, now, None) {
            return Some((start + i64::from(phase) * self.round_seconds, false));
        }
        let interval = self.raid.interval_seconds;
        let tick = (now - boot) / interval;
        if tick == 0 {
            return None;
        }
        let slot = boot + tick * interval;
        if now - slot >= self.wave_seconds
            || (phase > 0 && slot < start + i64::from(phase) * self.round_seconds)
        {
            return None;
        }
        self.raid.draw(world, slot).map(|boss| (slot, boss))
    }

    pub fn experience_percent(&self, start: i64, now: i64, completed: u16) -> i64 {
        if self.phase(start, now, completed) == Phase::Succeeded
            && now < self.end(start) + self.bonus_seconds
        {
            self.experience_percent
        } else {
            0
        }
    }
}

pub fn bewitched() -> Result<&'static Series, &'static str> {
    static RULE: OnceLock<Result<Series, &'static str>> = OnceLock::new();
    RULE.get_or_init(|| {
        let rule: Series = serde_json::from_str(include_str!(
            "../../../../content/encounters/world-quests/bewitched-rounds.json"
        ))
        .map_err(|_| "invalid Bewitched round declaration")?;
        if !rule.raid.valid()
            || rule.raid.interval_seconds <= rule.wave_seconds
            || rule.subjects.is_empty()
            || rule.subjects.len() > 366
            || !(1..=86400).contains(&rule.round_seconds)
            || !(1..=rule.round_seconds).contains(&rule.wave_seconds)
            || rule.goal <= 0
            || !(1..=86400 * 366).contains(&rule.bonus_seconds)
            || !(0..=100).contains(&rule.experience_percent)
        {
            return Err("invalid Bewitched round bounds");
        }
        Ok(rule)
    })
    .as_ref()
    .map_err(|error| *error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_rounds_close_independently_and_bonus_requires_every_round() -> Result<(), &'static str>
    {
        let rule = bewitched()?;
        let start = 1000;
        let end = rule.end(start);
        assert_eq!(rule.raid_slot(&[], start, start, start), None);
        let second = start + rule.round_seconds;
        assert_eq!(
            rule.raid_slot(&[], start, start, second),
            Some((second, false))
        );
        let at = start + rule.raid.interval_seconds;
        assert_eq!(
            rule.raid_slot(&[], start, start, at),
            rule.raid.draw(&[], at).map(|boss| (at, boss))
        );
        assert_eq!(
            rule.raid_slot(&[], start, start, at + rule.wave_seconds),
            None
        );
        assert_eq!(rule.phase(start, start - 1, 0), Phase::Upcoming);
        assert_eq!(rule.phase(start, start, 0), Phase::Round(0));
        assert_eq!(
            rule.phase(start, start + rule.round_seconds, 0),
            Phase::Failed
        );
        assert_eq!(
            rule.phase(start, start + rule.round_seconds, 1),
            Phase::Round(1)
        );
        assert_eq!(
            rule.credit(0, &rule.subjects[0].item, rule.goal - 1, 1),
            Some(rule.goal)
        );
        assert_eq!(rule.credit(0, &rule.subjects[0].item, rule.goal, 1), None);
        assert_eq!(rule.credit(1, &rule.subjects[0].item, 0, 1), None);
        assert!(rule.wave_due(start, start, None));
        assert!(!rule.wave_due(start, start, Some(start)));
        assert!(!rule.wave_due(start, start + rule.wave_seconds, None));
        assert!(rule.wave_due(start, start + rule.round_seconds, Some(start)));
        assert_eq!(rule.phase(start, end, rule.rounds() - 1), Phase::Failed);
        assert_eq!(rule.experience_percent(start, end, rule.rounds() - 1), 0);
        assert_eq!(rule.experience_percent(start, end - 1, rule.rounds()), 0);
        assert_eq!(
            rule.experience_percent(start, end, rule.rounds()),
            rule.experience_percent
        );
        assert_eq!(
            rule.experience_percent(start, end + rule.bonus_seconds, rule.rounds()),
            0
        );
        Ok(())
    }
}
