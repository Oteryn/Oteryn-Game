//! Calendar projection for the Channel countdown. No independent wall clock.
use super::last_creep::TRIAL;
use crate::durability::world_event::changes::utc_month_day;
use crate::durability::world_reset::PlannedWorldReset;

impl PlannedWorldReset {
    /// The coming Berlin save anchors all the rounds in the preceding save day.
    /// The save is in the same civil day in UTC. Both DST change months are excluded.
    pub fn competitive_notice(self) -> Option<(i64, &'static str)> {
        let reset = self.reset_at_unix_ms;
        let now = self.database_now_unix_ms;
        let period = TRIAL.period_seconds.checked_mul(1000)?;
        let lead = TRIAL.notice_seconds.checked_mul(1000)?;
        if period <= 0 || !(1..period).contains(&lead) || now >= reset {
            return None;
        }
        let (month, day) = utc_month_day(reset);
        if TRIAL.excluded_months.contains(&i32::from(month)) {
            return None;
        }
        let remaining = reset.checked_sub(now)?;
        let age = (lead - remaining).rem_euclid(period);
        let due = now.checked_sub(age)?;
        // Publish only during the announced minute, never catch up a stale warning.
        if now.div_euclid(60_000) != due.div_euclid(60_000) {
            return None;
        }
        let round_day = i32::from(day) - i32::from(due.checked_add(lead)? < reset);
        (TRIAL.first_day..TRIAL.final_day)
            .contains(&round_day)
            .then_some((due, TRIAL.notice_text))
    }
}
