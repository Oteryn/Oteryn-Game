use std::collections::{BTreeMap, BTreeSet};

use super::{TestResult, world_event_fixtures};
use oteryn_gameplay_foundation::scheduled_events::content_schedule;

#[test]
fn world_event_announcements_fit_every_calendar_and_change_combination() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| sweep().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "world event wire boundary thread panicked")??;
    Ok(())
}

fn sweep() -> TestResult {
    // The calendar is annual. Use one day for each distinct set of notices and
    // both reset parities, independently of the seeded world-change draw.
    let schedule = content_schedule();
    let mut dates = BTreeMap::new();
    for (index, days) in [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
        .into_iter()
        .enumerate()
    {
        let month = u8::try_from(index + 1)?;
        for day in 1..=days {
            let mut seasons = schedule.seasonal_at(month, day);
            seasons.sort_unstable();
            dates.entry(seasons.join("+")).or_insert((month, day));
        }
    }
    let mut found = BTreeSet::new();
    for (seasons, date) in dates {
        for epoch in [1, 2] {
            for mask in world_event_fixtures::announcement_limits(epoch, date)? {
                found.insert((seasons.clone(), epoch, mask));
            }
        }
    }

    let mut expected = BTreeSet::new();
    for row in include_str!("world_event_wire_limits.allowlist.tsv").lines() {
        let [finding, location, lane, seasons, epoch, mask] = row
            .split('\t')
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| "allowlist row")?;
        assert_eq!((finding, lane), ("events-03", "T7"));
        assert!(
            location
                .rsplit_once(':')
                .is_some_and(|(_, line)| line.parse::<u32>().is_ok())
        );
        assert!(expected.insert((
            seasons.to_owned(),
            epoch.parse::<u64>()?,
            mask.parse::<u8>()?
        )));
    }
    let unexpected: Vec<_> = found.difference(&expected).collect();
    let stale: Vec<_> = expected.difference(&found).collect();
    assert!(
        unexpected.is_empty() && stale.is_empty(),
        "unexpected announcements: {unexpected:?}; remove stale allowlist rows: {stale:?}",
    );
    Ok(())
}
