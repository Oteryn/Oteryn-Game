//! Calendar admission uses the same UTC epoch as the existing durable NPC owner.
use super::NpcRuleError;

pub(super) fn valid_date(month: u8, day: u8) -> bool {
    let maximum = match month {
        2 => 29, // Annual Feb 29 is eligible only when that date actually occurs.
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    (1..=maximum).contains(&day)
}

/// UTC scalar projections from the owner's transaction epoch, never from the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcUtcCalendar {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl NpcUtcCalendar {
    pub fn from_epoch(seconds: i64) -> Result<Self, NpcRuleError> {
        // Civil-from-days, as in durability/quest_state/npc_program.rs::utc_calendar_month.
        // Crystal 201189f data-global/npc/tamoril.lua:45-54 uses inclusive month/day bounds.
        // The existing Hot Cuisine source contract defines donor os.date as UTC.
        let days = seconds.div_euclid(86_400) + 719_468;
        let era = days.div_euclid(146_097);
        let day_of_era = days - era * 146_097;
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let month = shifted_month + if shifted_month < 10 { 3 } else { -9 };
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let convert = |value| {
            u8::try_from(value).map_err(|_| NpcRuleError::Arithmetic("calendar date".into()))
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        Ok(Self {
            year: i32::try_from(year)
                .map_err(|_| NpcRuleError::Arithmetic("calendar year".into()))?,
            month: convert(month)?,
            day: convert(day)?,
        })
    }
}

pub(in crate::quest) fn within(
    seconds: i64,
    start: (u8, u8),
    end: (u8, u8),
) -> Result<bool, NpcRuleError> {
    let calendar = NpcUtcCalendar::from_epoch(seconds)?;
    let date = (calendar.month, calendar.day);
    Ok(in_window(date, start, end))
}

fn in_window(date: (u8, u8), start: (u8, u8), end: (u8, u8)) -> bool {
    if start <= end {
        start <= date && date <= end
    } else {
        date >= start || date <= end
    }
}

pub(in crate::quest) fn valid_window(start: (u8, u8), end: (u8, u8)) -> bool {
    valid_date(start.0, start.1) && valid_date(end.0, end.1)
}

pub(in crate::quest) fn new_annual_window(
    previous: i64,
    now: i64,
    start: (u8, u8),
    end: (u8, u8),
) -> bool {
    let Ok(current) = NpcUtcCalendar::from_epoch(now) else {
        return false;
    };
    if !valid_window(start, end)
        || !in_window((current.month, current.day), start, end)
        || previous >= now
    {
        return false;
    }
    let epoch = |date: NpcUtcCalendar| {
        i64::from(date.year) - i64::from(start > end && (date.month, date.day) < start)
    };
    previous <= 0
        || NpcUtcCalendar::from_epoch(previous).is_ok_and(|date| epoch(date) < epoch(current))
}

#[cfg(test)]
mod annual_window_tests {
    use super::new_annual_window;

    #[test]
    fn annual_window_resets_at_opening_and_rejects_repeated_and_out_of_season_claims() {
        let start = (1, 14);
        let end = (2, 12);
        let opening_2026 = 1_768_348_800;
        let closing_2026 = opening_2026 + 29 * 86_400;
        assert!(new_annual_window(-1, opening_2026, start, end));
        assert!(!new_annual_window(-1, opening_2026 - 1, start, end));
        assert!(!new_annual_window(-1, closing_2026 + 86_400, start, end));
        assert!(!new_annual_window(opening_2026, closing_2026, start, end));
        assert!(new_annual_window(
            closing_2026,
            opening_2026 + 365 * 86_400,
            start,
            end
        ));
        assert!(!new_annual_window(
            opening_2026 - 14 * 86_400,
            opening_2026,
            (12, 20),
            end
        ));
        assert!(new_annual_window(
            opening_2026 - 30 * 86_400,
            opening_2026,
            (12, 20),
            end
        ));
    }
}
