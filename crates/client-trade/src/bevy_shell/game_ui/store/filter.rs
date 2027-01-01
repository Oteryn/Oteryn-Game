//! The filter of the history: words of the description and the days of the player's computer. The
//! server has no such request, so it works on the page that is shown.
use super::*;
use jiff::{civil::Date, tz::TimeZone};

/// The first second of the typed day, or of the day after it.
fn second(zone: &TimeZone, text: &str, after: bool) -> Option<u64> {
    let day: Date = text.trim().parse().ok()?;
    let day = if after { day.tomorrow().ok()? } else { day };
    let at = day.to_zoned(zone.clone()).ok()?.timestamp().as_second();
    u64::try_from(at).ok()
}
/// The typed range in seconds. An empty day leaves its side open.
fn range(zone: &TimeZone, since: &str, until: &str) -> Option<(u64, Option<u64>)> {
    let from = if since.trim().is_empty() {
        0
    } else {
        second(zone, since, false)?
    };
    let through = if until.trim().is_empty() {
        None
    } else {
        Some(second(zone, until, true)?.checked_sub(1)?)
    };
    through
        .is_none_or(|through| from <= through)
        .then_some((from, through))
}
pub(super) fn apply(link: &crate::play::PlayLink, state: &mut State) -> bool {
    let zone = TimeZone::system();
    let range = range(&zone, &state.fields[SINCE], &state.fields[UNTIL]);
    state.misdated = range.is_none();
    state.dirty = true;
    let Some((from, through)) = range else {
        return false;
    };
    let words = state.fields[WORDS].trim();
    if state.page == Page::Ledger {
        let through = through.map_or_else(String::new, |at| at.to_string());
        link.coin_history_filter(words, &from.to_string(), &through)
    } else {
        let from = from.saturating_mul(1000).to_string();
        let through = through.map_or_else(String::new, |at| {
            at.saturating_mul(1000).saturating_add(999).to_string()
        });
        link.purchase_history_filter(words, &from, &through)
    }
}
/// The filter of the shown history: its words in small letters and its seconds.
pub(super) struct Filter {
    words: String,
    from: u64,
    through: Option<u64>,
}
impl Filter {
    pub fn of(page: Page, snapshot: &Snapshot) -> Self {
        if page == Page::Ledger {
            let history = &snapshot.store.coin_history;
            Self {
                words: history.kind.to_lowercase(),
                from: history.from,
                through: history.until,
            }
        } else {
            let history = &snapshot.history;
            Self {
                words: history.offer_filter.to_lowercase(),
                from: history.from_ms / 1000,
                through: history.until_ms.map(|at| at / 1000),
            }
        }
    }
    pub fn fits(&self, date: u64, text: &str) -> bool {
        let date = offers::seconds(date);
        text.to_lowercase().contains(&self.words)
            && date >= self.from
            && self.through.is_none_or(|through| date <= through)
    }
}
/// Each history has its own filter: the fields show the one of the history that opens.
pub(super) fn seed(state: &mut State, snapshot: &Snapshot) {
    if state.page == state.filtered {
        return;
    }
    state.filtered = state.page;
    state.misdated = false;
    if state.page == Page::Products {
        return;
    }
    let filter = Filter::of(state.page, snapshot);
    let day = |at: u64| offers::date(at).chars().take(10).collect::<String>();
    state.fields[SINCE] = if filter.from == 0 {
        String::new()
    } else {
        day(filter.from)
    };
    state.fields[UNTIL] = filter.through.map_or_else(String::new, day);
    state.fields[WORDS] = filter.words;
}

#[test]
fn the_days_of_the_filter_are_whole_days_of_the_players_computer() {
    let utc = &TimeZone::UTC;
    assert_eq!(range(utc, "", " "), Some((0, None)));
    assert_eq!(
        range(utc, "1970-01-02", "1970-01-02"),
        Some((86_400, Some(172_799)))
    );
    let warsaw = &TimeZone::fixed(jiff::tz::offset(2));
    assert_eq!(range(warsaw, "1970-01-02", ""), Some((79_200, None)));
    assert_eq!(range(utc, "1970-01-03", "1970-01-02"), None);
    assert_eq!(range(utc, "yesterday", ""), None);
}
