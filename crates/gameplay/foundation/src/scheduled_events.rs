//! W05d events scheduler: rate events active between a start and an end instant.
//!
//! Donor: zimbadev/crystalserver@ff7ede593c69d4c658b382c97443e8155926924a (an OTS hypothesis
//! source), `data/XML/events.xml` read by `src/game/scheduling/events_scheduler.cpp`.
//! - Window: `startdate`/`enddate` are `MM/DD/YYYY` (`events_scheduler.cpp:29-33`); `hour`
//!   sets both times, `starthour` defaults to `00:00` and `endhour` to `23:59:59` (`:336-338`);
//!   an end before its start is refused (`:345-348`); an event is active while
//!   `start <= now <= end`, both edges inclusive (`:350-352`).
//! - Rates: whole percentages, 100 neutral (`data/global.lua:69-73`); each present `ingame`
//!   attribute compounds `schedule * rate / 100` (`events_scheduler.cpp:369-397`, setters
//!   `events_scheduler.hpp:67-111`), so overlapping events multiply.
//! - Uses: experience `data/libs/functions/player.lua:428-429`; loot chance
//!   `data/libs/functions/functions.lua:68-70`; respawn interval `* 100 / rate`, kept within
//!   1 s..1 day (`src/creatures/monsters/spawns/spawn_monster.cpp:443-458`); skill and magic
//!   tries `data/events/scripts/player.lua:658`. Personal boss loot has its own rate
//!   (`events_scheduler.cpp:381-384`, `data/libs/functions/monstertype.lua:12-15`).
//!
//! - Forge chance is a whole percentage too, but adds to the fusion success chance:
//!   `base + chance - 100` (`game.cpp:11213-11218`). It is one stored value, so of two
//!   overlapping events the later one decides (`events_scheduler.cpp:177-181,277-279`).
//! - Fast Exercise is a boolean flag from Crystal 201189f8
//!   `data/json/eventscheduler/events.json:40-46`. Any active Fast Exercise window enables it.
//!
//! Crystal reads the host's local clock once at startup. Oteryn reads UTC at each use, as the
//! Rashid rotation fixes its calendar to UTC (`rashid_schedule.rs`).

use oteryn_gameplay_domain::domain::const_json::ConstJson;
use serde::Deserialize;
use std::sync::OnceLock;

const SCHEDULE: &str = include_str!("../../../../content/encounters/event-schedule/schedule.json");
/// `data/global.lua:69-73`: the neutral rate of every schedule.
pub const NEUTRAL_RATE: u32 = 100;
/// Rapid Respawn multiplier for eligible home spawns.
pub const RAPID_RESPAWN_RATE: u32 = {
    let mut json = ConstJson::new(include_str!(
        "../../../../content/encounters/event-schedule/rapid-respawn-rate.json"
    ));
    let rate = json.u32();
    json.finish();
    rate
};

#[test]
fn rapid_respawn_rate_loads() -> Result<(), serde_json::Error> {
    let rate: u32 = serde_json::from_str(include_str!(
        "../../../../content/encounters/event-schedule/rapid-respawn-rate.json"
    ))?;
    assert_eq!(rate, RAPID_RESPAWN_RATE);
    assert!(rate > NEUTRAL_RATE && rate.is_multiple_of(NEUTRAL_RATE));
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EventSelectors {
    overload: &'static str,
    excluded_islands: [&'static str; 2],
}

// Invalid embedded data must never produce partial rules.
#[allow(clippy::expect_used)]
static EVENT_SELECTORS: std::sync::LazyLock<EventSelectors> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../content/encounters/event-schedule/event-selectors.json"
    ))
    .expect("invalid encounters/event-schedule/event-selectors")
});

#[test]
fn event_selectors_loads() {
    assert!(EVENT_SELECTORS.excluded_islands[0] != EVENT_SELECTORS.excluded_islands[1]);
}

const ISLANDS: &str =
    include_str!("../../../../content/world/areas/islands/islands-00000-00062.json");
/// `spawn_monster.cpp:35-36`: an event-scaled respawn interval stays within 1 s and one day.
const MIN_RESPAWN_MICROS: u64 = 1_000_000;
const MAX_RESPAWN_MICROS: u64 = 86_400_000_000;

/// Whole-percentage event rates and the event flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventRates {
    pub experience: u32,
    pub loot: u32,
    pub boss_loot: u32,
    pub spawn: u32,
    pub rapid_respawn: bool,
    pub skill: u32,
    pub forge_chance: u32,
    pub fast_exercise: bool,
    pub double_daily_rewards: bool,
    pub exaltation_overload: bool,
    pub overload_profile: Option<ExaltationOverload>,
}

impl EventRates {
    /// The combined event rate for eligible home spawns.
    pub fn home_spawn_rate(self) -> u32 {
        if self.rapid_respawn {
            self.spawn.saturating_mul(RAPID_RESPAWN_RATE / NEUTRAL_RATE)
        } else {
            self.spawn
        }
    }
}

impl Default for EventRates {
    fn default() -> Self {
        Self {
            experience: NEUTRAL_RATE,
            loot: NEUTRAL_RATE,
            boss_loot: NEUTRAL_RATE,
            spawn: NEUTRAL_RATE,
            rapid_respawn: false,
            skill: NEUTRAL_RATE,
            forge_chance: NEUTRAL_RATE,
            fast_exercise: false,
            double_daily_rewards: false,
            exaltation_overload: false,
            overload_profile: None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceSchedule {
    events: Vec<SourceEvent>,
    /// Annual gameplay windows share the reset owner's calendar with their producers.
    #[serde(default, rename = "seasonal")]
    seasonal: Vec<SourceSeasonalEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceSeasonalEvent {
    event: String,
    source: String,
    windows: Vec<SourceSeasonalWindow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceSeasonalWindow {
    start: SourceMonthDay,
    end_exclusive: SourceMonthDay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceMonthDay {
    month: u8,
    day: u8,
}

impl SourceMonthDay {
    fn valid(self) -> bool {
        let maximum = match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => 29,
            _ => return false,
        };
        (1..=maximum).contains(&self.day)
    }
}

/// One `events.xml` `<event>` with its `<ingame>` rates (absent attributes stay 100).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceEvent {
    name: String,
    startdate: String,
    enddate: String,
    #[serde(default)]
    hour: Option<String>,
    #[serde(default)]
    starthour: Option<String>,
    #[serde(default)]
    endhour: Option<String>,
    #[serde(default)]
    ingame: SourceRates,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceRates {
    exprate: Option<u32>,
    lootrate: Option<u32>,
    bosslootrate: Option<u32>,
    spawnrate: Option<u32>,
    #[serde(default)]
    rapid_respawn: bool,
    skillrate: Option<u32>,
    forgechance: Option<u32>,
    #[serde(default)]
    fastexercise: bool,
    #[serde(default)]
    double_daily_rewards: bool,
    exaltation_overload: Option<ExaltationOverload>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScheduledEvent {
    name: String,
    start_unix: i64,
    end_unix: i64,
    rates: EventRates,
}

/// Why a schedule source was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScheduleError {
    Json(String),
    /// The event's date or time is not a valid `MM/DD/YYYY` / `HH:MM[:SS]`.
    DateTime(String),
    /// The event ends before it starts.
    EndBeforeStart(String),
    InvalidSeasonalWindow(String),
    InvalidIslandExclusions,
}

/// A validated event schedule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Schedule {
    events: Vec<ScheduledEvent>,
    seasonal: Vec<SourceSeasonalEvent>,
}

impl Schedule {
    /// Parses the content form of `events.xml`. Unlike Crystal, which logs and skips a bad event
    /// (`events_scheduler.cpp:340-348`), a bad event refuses the whole schedule.
    pub fn parse(source: &str) -> Result<Self, ScheduleError> {
        let source: SourceSchedule =
            serde_json::from_str(source).map_err(|error| ScheduleError::Json(error.to_string()))?;
        let mut events = Vec::with_capacity(source.events.len());
        for event in source.events {
            let start_hour = event
                .starthour
                .as_deref()
                .or(event.hour.as_deref())
                .unwrap_or("00:00");
            let end_hour = event
                .endhour
                .as_deref()
                .or(event.hour.as_deref())
                .unwrap_or("23:59:59");
            let (Some(start_unix), Some(end_unix)) = (
                utc_instant(&event.startdate, start_hour),
                utc_instant(&event.enddate, end_hour),
            ) else {
                return Err(ScheduleError::DateTime(event.name));
            };
            if end_unix < start_unix {
                return Err(ScheduleError::EndBeforeStart(event.name));
            }
            let rate = |rate: Option<u32>| rate.unwrap_or(NEUTRAL_RATE);
            let legacy_rapid_respawn = event.ingame.spawnrate == Some(RAPID_RESPAWN_RATE);
            events.push(ScheduledEvent {
                start_unix,
                end_unix,
                rates: EventRates {
                    experience: rate(event.ingame.exprate),
                    loot: rate(event.ingame.lootrate),
                    boss_loot: rate(event.ingame.bosslootrate),
                    spawn: if legacy_rapid_respawn {
                        NEUTRAL_RATE
                    } else {
                        rate(event.ingame.spawnrate)
                    },
                    rapid_respawn: legacy_rapid_respawn || event.ingame.rapid_respawn,
                    skill: rate(event.ingame.skillrate),
                    forge_chance: rate(event.ingame.forgechance),
                    fast_exercise: event.ingame.fastexercise,
                    double_daily_rewards: event.ingame.double_daily_rewards,
                    exaltation_overload: event.name == EVENT_SELECTORS.overload
                        || event.ingame.exaltation_overload.is_some(),
                    overload_profile: event.ingame.exaltation_overload,
                },
                name: event.name,
            });
        }
        let mut names = std::collections::BTreeSet::new();
        for event in &source.seasonal {
            if event.event.is_empty()
                || event.event.len() > 64
                || !event
                    .event
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
                || event.source.is_empty()
                || !names.insert(event.event.as_str())
                || event.windows.is_empty()
                || event.windows.len() > 8
                || event.windows.iter().any(|window| {
                    !window.start.valid()
                        || !window.end_exclusive.valid()
                        || window.start == window.end_exclusive
                })
            {
                return Err(ScheduleError::InvalidSeasonalWindow(event.event.clone()));
            }
        }
        Ok(Self {
            events,
            seasonal: source.seasonal,
        })
    }

    /// Active annual events on the reset owner's server-save date. Half-open
    /// bounds are committed content: Crystal a_piece_of_cake_config.lua:121-124,
    /// 547-553; the accepted Halloween/Cake source windows remain in schedule.json.
    /// Christmas availability follows its separately cited source date there.
    pub fn seasonal_at(&self, month: u8, day: u8) -> Vec<&str> {
        let date = SourceMonthDay { month, day };
        if !date.valid() {
            return Vec::new();
        }
        self.seasonal
            .iter()
            .filter(|event| {
                event.windows.iter().any(|window| {
                    if window.start < window.end_exclusive {
                        window.start <= date && date < window.end_exclusive
                    } else {
                        window.start <= date || date < window.end_exclusive
                    }
                })
            })
            .map(|event| event.event.as_str())
            .collect()
    }

    fn active_events_at(&self, unix_seconds: i64) -> impl Iterator<Item = (&str, EventRates)> {
        self.events
            .iter()
            .filter(move |event| (event.start_unix..=event.end_unix).contains(&unix_seconds))
            .map(|event| (event.name.as_str(), event.rates))
    }

    /// The compounded rates at a UTC instant; both window edges are inclusive.
    /// SV10: Crystal ff7ede59 `src/game/scheduling/events_scheduler.hpp:67-110` multiplies
    /// overlapping percentages; two 200% schedules therefore yield 400%, not 300%.
    pub fn rates_at(&self, unix_seconds: i64) -> EventRates {
        let compound = |schedule: u32, rate: u32| {
            u32::try_from(u64::from(schedule) * u64::from(rate) / u64::from(NEUTRAL_RATE))
                .unwrap_or(u32::MAX)
        };
        self.active_events_at(unix_seconds)
            .fold(EventRates::default(), |active, (_, rates)| EventRates {
                experience: compound(active.experience, rates.experience),
                loot: compound(active.loot, rates.loot),
                boss_loot: compound(active.boss_loot, rates.boss_loot),
                spawn: compound(active.spawn, rates.spawn),
                rapid_respawn: active.rapid_respawn || rates.rapid_respawn,
                skill: compound(active.skill, rates.skill),
                forge_chance: if rates.forge_chance == NEUTRAL_RATE {
                    active.forge_chance
                } else {
                    rates.forge_chance
                },
                fast_exercise: active.fast_exercise || rates.fast_exercise,
                double_daily_rewards: active.double_daily_rewards || rates.double_daily_rewards,
                overload_profile: rates.overload_profile.or(active.overload_profile),
                exaltation_overload: active.exaltation_overload || rates.exaltation_overload,
            })
    }

    /// Integrate the skill percentage over a half-open training interval in Unix microseconds.
    fn skill_percent_micros(&self, mut start: i64, end: i64) -> u128 {
        const MICROS_PER_SECOND: i64 = 1_000_000;
        let mut weighted = 0;
        while start < end {
            let next = self
                .events
                .iter()
                .filter(|event| event.rates.skill != NEUTRAL_RATE)
                .flat_map(|event| [event.start_unix, event.end_unix + 1])
                .map(|second| second * MICROS_PER_SECOND)
                .filter(|edge| *edge > start)
                .min()
                .map_or(end, |edge| edge.min(end));
            let rate = self.rates_at(start.div_euclid(MICROS_PER_SECOND)).skill;
            weighted += u128::from(next.abs_diff(start)) * u128::from(rate);
            start = next;
        }
        weighted
    }
}

fn embedded_schedule() -> &'static Result<Schedule, ScheduleError> {
    static SCHEDULE_CELL: OnceLock<Result<Schedule, ScheduleError>> = OnceLock::new();
    SCHEDULE_CELL.get_or_init(|| Schedule::parse(SCHEDULE))
}

/// The boot check: it refuses an unreadable schedule, which would leave every rate neutral.
pub fn check() -> Result<(), ScheduleError> {
    exclusions().ok_or(ScheduleError::InvalidIslandExclusions)?;
    embedded_schedule()
        .as_ref()
        .map(|_| ())
        .map_err(Clone::clone)
}

/// The committed schedule under `content/encounters/event-schedule/`.
pub fn content_schedule() -> &'static Schedule {
    static NEUTRAL: OnceLock<Schedule> = OnceLock::new();
    embedded_schedule()
        .as_ref()
        .unwrap_or_else(|_| NEUTRAL.get_or_init(Schedule::default))
}

/// The rates at a captured UTC second, for settlement against the original event window.
pub fn rates_at(unix_seconds: i64) -> EventRates {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(rates) = test_clock::rates(unix_seconds) {
        return rates;
    }
    content_schedule().rates_at(unix_seconds)
}

/// The scheduled skill percentage integrated over the eligible training interval.
pub fn skill_percent_micros(start: i64, end: i64) -> u128 {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(weighted) = test_clock::skill_percent_micros(start, end) {
        return weighted;
    }
    content_schedule().skill_percent_micros(start, end)
}

/// The rates in force now: the content schedule at the current UTC second.
pub fn current_rates() -> EventRates {
    rates_at(current_unix_micros().div_euclid(1_000_000))
}

/// The UTC clock used by the event schedule, including its test override.
pub fn current_unix_micros() -> i64 {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(now) = test_clock::now() {
        return now.saturating_mul(1_000_000);
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_micros()).ok())
        .unwrap_or(0)
}

#[derive(Deserialize)]
struct Footprint {
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
}

fn parse_exclusions(source: &str) -> Option<[Footprint; 2]> {
    #[derive(Deserialize)]
    struct Islands {
        records: Vec<Island>,
    }

    #[derive(Deserialize)]
    struct Island {
        declaration: IslandDeclaration,
    }

    #[derive(Deserialize)]
    struct IslandDeclaration {
        name: String,
        footprint: Option<Footprint>,
    }

    let islands: Islands = serde_json::from_str(source).ok()?;
    let mut slots = [None, None];
    for island in islands.records {
        let island = island.declaration;
        let Some(index) = EVENT_SELECTORS
            .excluded_islands
            .iter()
            .position(|name| *name == island.name)
        else {
            continue;
        };
        let slot = &mut slots[index];
        let footprint = island.footprint?;
        if footprint.min_x > footprint.max_x
            || footprint.min_y > footprint.max_y
            || slot.replace(footprint).is_some()
        {
            return None;
        }
    }
    let [first, second] = slots;
    Some([first?, second?])
}

fn exclusions() -> Option<&'static [Footprint; 2]> {
    static EXCLUDED: OnceLock<Option<[Footprint; 2]>> = OnceLock::new();
    EXCLUDED.get_or_init(|| parse_exclusions(ISLANDS)).as_ref()
}

/// Global excludes the two starting islands. The surface footprints identify
/// the islands by horizontal position, including their underground levels.
pub fn exaltation_overload_allowed_at(x: i32, y: i32) -> bool {
    exclusions().is_some_and(|islands| {
        islands.iter().all(|island| {
            !((island.min_x..=island.max_x).contains(&x)
                && (island.min_y..=island.max_y).contains(&y))
        })
    })
}

/// Experience, a loot chance or skill tries under `percent` (floor).
pub fn scale_gain(value: u64, percent: u32) -> u64 {
    if percent == NEUTRAL_RATE {
        return value;
    }
    u64::try_from(u128::from(value) * u128::from(percent) / u128::from(NEUTRAL_RATE))
        .unwrap_or(u64::MAX)
}

/// A respawn delay under a spawn rate: `delay * 100 / rate`, kept within 1 s..1 day. A neutral
/// rate leaves the content delay as it is.
pub fn scale_respawn_delay_micros(delay_micros: u64, percent: u32) -> u64 {
    if percent == NEUTRAL_RATE {
        return delay_micros;
    }
    let scaled = u128::from(delay_micros) * u128::from(NEUTRAL_RATE) / u128::from(percent.max(1));
    u64::try_from(scaled)
        .unwrap_or(u64::MAX)
        .clamp(MIN_RESPAWN_MICROS, MAX_RESPAWN_MICROS)
}

/// Seconds since the Unix epoch of a `MM/DD/YYYY` date at `HH:MM[:SS]` UTC
/// (`events_scheduler.cpp:29-63`).
fn utc_instant(date: &str, time: &str) -> Option<i64> {
    let mut date = date.split('/').map(|part| part.trim().parse::<i64>().ok());
    let (Some(Some(month)), Some(Some(day)), Some(Some(year)), None) =
        (date.next(), date.next(), date.next(), date.next())
    else {
        return None;
    };
    let parts: Vec<Option<i64>> = time
        .split(':')
        .map(|part| part.trim().parse::<i64>().ok())
        .collect();
    let (hour, minute, second) = match parts.as_slice() {
        [Some(hour), Some(minute)] => (*hour, *minute, 0),
        [Some(hour), Some(minute), Some(second)] => (*hour, *minute, *second),
        _ => return None,
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let month_days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if !(1970..=9999).contains(&year)
        || !(1..=month_days).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return None;
    }
    // Howard Hinnant's days-from-civil.
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// A per-thread schedule and clock for tests that drive real gameplay paths across an event window.
#[cfg(any(test, feature = "test-support"))]
pub mod test_clock {
    use super::{EventRates, Schedule};
    use std::cell::RefCell;

    thread_local! {
        static CLOCK: RefCell<Option<(Schedule, i64)>> = const { RefCell::new(None) };
    }

    /// Restores the previous clock of this thread when dropped.
    pub struct Guard(Option<(Schedule, i64)>);

    impl Drop for Guard {
        fn drop(&mut self) {
            let previous = self.0.take();
            CLOCK.with(|clock| *clock.borrow_mut() = previous);
        }
    }

    /// Until the guard drops, `current_rates` on this thread reads `schedule` at `unix_seconds`.
    pub fn set(schedule: Schedule, unix_seconds: i64) -> Guard {
        Guard(CLOCK.with(|clock| clock.borrow_mut().replace((schedule, unix_seconds))))
    }

    pub(super) fn skill_percent_micros(start: i64, end: i64) -> Option<u128> {
        CLOCK.with(|clock| {
            clock
                .borrow()
                .as_ref()
                .map(|(schedule, _)| schedule.skill_percent_micros(start, end))
        })
    }

    pub(super) fn now() -> Option<i64> {
        CLOCK.with(|clock| clock.borrow().as_ref().map(|(_, now)| *now))
    }

    pub(super) fn rates(unix_seconds: i64) -> Option<EventRates> {
        CLOCK.with(|clock| {
            clock
                .borrow()
                .as_ref()
                .map(|(schedule, _)| schedule.rates_at(unix_seconds))
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test fixtures")]
mod tests {
    use super::*;

    #[test]
    fn double_daily_rewards_window() -> Result<(), ScheduleError> {
        let schedule = Schedule::parse(
            r#"{"events":[{"name":"Double Daily Rewards","startdate":"10/02/2026","starthour":"04:00","enddate":"10/06/2026","endhour":"04:00","ingame":{"double_daily_rewards":true}}]}"#,
        )?;
        let start = utc_instant("10/02/2026", "04:00").expect("start");
        let end = utc_instant("10/06/2026", "04:00").expect("end");
        assert!(!schedule.rates_at(start - 1).double_daily_rewards);
        assert!(schedule.rates_at(start).double_daily_rewards);
        assert!(schedule.rates_at(end).double_daily_rewards);
        assert!(!schedule.rates_at(end + 1).double_daily_rewards);
        Ok(())
    }

    #[test]
    fn forge_chance_window_and_later_overlap() -> Result<(), ScheduleError> {
        // The first event is Crystal 201189f8 data/json/eventscheduler/events.json:4-9.
        let schedule = Schedule::parse(
            r#"{"events":[{"name":"Forge Time","startdate":"11/12/2024","enddate":"11/17/2024","ingame":{"forgechance":120}},{"name":"Later","startdate":"11/17/2024","enddate":"11/18/2024","ingame":{"forgechance":110}},{"name":"Loot","startdate":"11/12/2024","enddate":"11/18/2024","ingame":{"lootrate":200}}]}"#,
        )?;
        let start = utc_instant("11/12/2024", "00:00").expect("start");
        let overlap = utc_instant("11/17/2024", "00:00").expect("overlap");
        assert_eq!(schedule.rates_at(start - 1).forge_chance, NEUTRAL_RATE);
        assert_eq!(schedule.rates_at(start).forge_chance, 120);
        assert_eq!(schedule.rates_at(overlap).forge_chance, 110);
        Ok(())
    }

    #[test]
    fn overload_requires_both_distinct_valid_islands() {
        let islands = parse_exclusions(ISLANDS).expect("embedded island footprints");
        for island in islands {
            assert!(!exaltation_overload_allowed_at(island.min_x, island.max_y));
        }
        assert!(exaltation_overload_allowed_at(i32::MAX, i32::MAX));
        assert!(parse_exclusions(&ISLANDS.replace("Rookgaard", "Dawnport")).is_none());
        assert!(parse_exclusions(&ISLANDS.replace("Dawnport", "missing")).is_none());
        let mut data: serde_json::Value = serde_json::from_str(ISLANDS).expect("islands");
        for row in data["records"].as_array_mut().expect("records") {
            if row["declaration"]["name"] == "Dawnport" {
                row["declaration"]["footprint"]["min_x"] = i32::MAX.into();
            }
        }
        assert!(parse_exclusions(&data.to_string()).is_none());
    }

    #[test]
    fn exaltation_overload_only_during_the_scheduled_window() -> Result<(), &'static str> {
        let schedule = content_schedule();
        let start = utc_instant("04/03/2026", "08:00").ok_or("invalid start")?;
        let end = utc_instant("04/06/2026", "08:00").ok_or("invalid end")?;
        assert!(!schedule.rates_at(start - 1).exaltation_overload);
        assert!(schedule.rates_at(start).exaltation_overload);
        assert!(schedule.rates_at(end - 1).exaltation_overload);
        assert!(!schedule.rates_at(end).exaltation_overload);
        Ok(())
    }

    #[test]
    fn w05d_annual_calendar_retains_holiday_sources_for_production() -> Result<(), ScheduleError> {
        let schedule = Schedule::parse(SCHEDULE)?;
        assert!(format!("{schedule:?}").contains("halloween"));
        assert!(format!("{schedule:?}").contains("piece_of_cake"));
        Ok(())
    }

    #[test]
    fn w05d_annual_windows_are_half_open_and_wrap_across_years() -> Result<(), ScheduleError> {
        let schedule = Schedule::parse(SCHEDULE)?;
        assert!(schedule.seasonal_at(10, 30).is_empty());
        assert_eq!(schedule.seasonal_at(10, 31), ["halloween"]);
        assert_eq!(schedule.seasonal_at(11, 2), ["halloween"]);
        assert!(schedule.seasonal_at(11, 3).is_empty());
        assert_eq!(schedule.seasonal_at(2, 21), ["piece_of_cake"]);
        assert!(schedule.seasonal_at(2, 27).is_empty());
        assert_eq!(schedule.seasonal_at(12, 12), ["christmas"]);
        assert!(schedule.seasonal_at(12, 31).is_empty());
        let wrapped = Schedule::parse(
            r#"{"events":[],"seasonal":[{"event":"test","source":"fixture","windows":[{"start":{"month":12,"day":31},"end_exclusive":{"month":1,"day":2}}]}]}"#,
        )?;
        assert_eq!(wrapped.seasonal_at(12, 31), ["test"]);
        assert_eq!(wrapped.seasonal_at(1, 1), ["test"]);
        assert!(wrapped.seasonal_at(1, 2).is_empty());
        assert!(wrapped.seasonal_at(2, 30).is_empty());
        assert!(Schedule::parse(r#"{"events":[],"seasonal":[{"event":"invalid","source":"fixture","windows":[{"start":{"month":2,"day":30},"end_exclusive":{"month":3,"day":2}}]}]}"#).is_err());
        Ok(())
    }

    /// 2030-01-01T00:00:00Z and 2030-01-02T23:59:59Z.
    const START: i64 = 1_893_456_000;
    const END: i64 = 1_893_628_799;

    fn double_weekend() -> Schedule {
        Schedule::parse(
            r#"{"events":[{"name":"double","startdate":"01/01/2030","enddate":"01/02/2030",
                "ingame":{"exprate":200,"lootrate":150,"bosslootrate":250,"spawnrate":200,"skillrate":300}}]}"#,
        )
        .expect("schedule")
    }

    #[test]
    fn w05d_window_edges_are_inclusive_and_outside_is_neutral() {
        let schedule = double_weekend();
        let active = EventRates {
            experience: 200,
            loot: 150,
            boss_loot: 250,
            spawn: 200,
            skill: 300,
            fast_exercise: false,
            ..EventRates::default()
        };
        assert_eq!(schedule.rates_at(START - 1), EventRates::default());
        assert_eq!(schedule.rates_at(START), active);
        assert_eq!(schedule.rates_at(END), active);
        assert_eq!(schedule.rates_at(END + 1), EventRates::default());
    }

    #[test]
    fn legacy_rapid_respawn_normalizes_before_generic_rate_compounding() -> Result<(), ScheduleError>
    {
        let schedule = Schedule::parse(
            r#"{"events":[
                {"name":"Rapid Respawn","startdate":"01/01/2030","enddate":"01/01/2030","ingame":{"spawnrate":500}},
                {"name":"Spawn bonus","startdate":"01/01/2030","enddate":"01/01/2030","ingame":{"spawnrate":200}}
            ]}"#,
        )?;
        let rates = schedule.rates_at(1_893_456_000);
        assert!(rates.rapid_respawn);
        assert_eq!(rates.spawn, 200);
        assert_eq!(rates.home_spawn_rate(), 1_000);
        Ok(())
    }

    #[test]
    fn w05d_hours_overlaps_and_refusals_follow_the_donor_loader() {
        let schedule = Schedule::parse(
            r#"{"events":[
                {"name":"a","startdate":"03/01/2030","enddate":"03/01/2030","starthour":"10:30",
                 "endhour":"12:00","ingame":{"exprate":150,"bosslootrate":150}},
                {"name":"b","startdate":"03/01/2030","enddate":"03/01/2030","hour":"11:00",
                 "ingame":{"exprate":200,"lootrate":50,"bosslootrate":200}}]}"#,
        )
        .expect("schedule");
        // 2030-03-01T00:00:00Z.
        let day = 1_898_553_600;
        assert_eq!(
            schedule
                .rates_at(day + 10 * 3_600 + 29 * 60 + 59)
                .experience,
            100
        );
        assert_eq!(
            schedule.rates_at(day + 10 * 3_600 + 30 * 60).experience,
            150
        );
        // `hour` makes event b a single instant; both events compound there.
        let both = schedule.rates_at(day + 11 * 3_600);
        assert_eq!((both.experience, both.loot, both.boss_loot), (300, 50, 300));
        assert_eq!(schedule.rates_at(day + 11 * 3_600 + 1).experience, 150);
        assert_eq!(schedule.rates_at(day + 12 * 3_600 + 1).experience, 100);
        assert_eq!(
            Schedule::parse(
                r#"{"events":[{"name":"x","startdate":"01/02/2030","enddate":"01/01/2030"}]}"#
            ),
            Err(ScheduleError::EndBeforeStart("x".into()))
        );
        assert_eq!(
            Schedule::parse(
                r#"{"events":[{"name":"y","startdate":"02/30/2030","enddate":"03/01/2030"}]}"#
            ),
            Err(ScheduleError::DateTime("y".into()))
        );
    }

    #[test]
    fn w05d_content_schedule_parses_and_is_neutral_outside_events() {
        let schedule = Schedule::parse(SCHEDULE).expect("content schedule");
        assert_eq!(&schedule, content_schedule());
        assert_eq!(check(), Ok(()));
        assert!(matches!(Schedule::parse("{"), Err(ScheduleError::Json(_))));
        assert_eq!(schedule.events.len(), 15);
        let outside_events = 1_704_067_200;
        assert_eq!(schedule.rates_at(outside_events), EventRates::default());
        let _clock = test_clock::set(schedule, outside_events);
        assert_eq!(current_rates(), EventRates::default());
    }

    #[test]
    fn fast_exercise_schedule_is_inclusive_at_both_window_edges() {
        // Crystal's 2024-11-12 through 2024-11-17 window in the production UTC schedule.
        let start = 1_731_369_600;
        let end = 1_731_887_999;
        let schedule = content_schedule();
        assert_eq!(schedule.rates_at(start - 1), EventRates::default());
        let active = EventRates {
            loot: 200,
            fast_exercise: true,
            forge_chance: 120,
            ..EventRates::default()
        };
        assert_eq!(schedule.rates_at(start), active);
        assert_eq!(schedule.rates_at(end), active);
        assert_eq!(schedule.rates_at(end + 1), EventRates::default());
    }

    #[test]
    fn global_june_weekend_lists_both_active_events() -> Result<(), ScheduleError> {
        let schedule = Schedule::parse(SCHEDULE)?;
        let start = utc_instant("06/05/2026", "08:00").expect("server save");
        assert_eq!(
            schedule
                .active_events_at(start)
                .map(|(name, _)| name)
                .collect::<Vec<_>>(),
            ["Rapid Respawn", "Double Skill"]
        );
        let loot = utc_instant("10/04/2024", "08:00").expect("server save");
        assert_eq!(schedule.rates_at(loot - 1).loot, 100);
        assert_eq!(schedule.rates_at(loot).loot, 200);
        assert_eq!(schedule.rates_at(loot + 3 * 86400).loot, 100);
        Ok(())
    }

    #[test]
    fn committed_bonus_weekends_apply_only_between_server_saves()
    -> Result<(), Box<dyn std::error::Error>> {
        let schedule = Schedule::parse(SCHEDULE).map_err(|error| format!("{error:?}"))?;
        for (start, end, hour, experience, spawn, skill) in [
            ("02/06/2026", "02/09/2026", "09:00", 100, 500, 100),
            ("03/06/2026", "03/09/2026", "09:00", 200, 100, 200),
            ("05/01/2026", "05/04/2026", "08:00", 200, 100, 200),
            ("06/05/2026", "06/08/2026", "08:00", 100, 500, 200),
            ("07/03/2026", "07/06/2026", "08:00", 200, 100, 200),
            ("08/07/2026", "08/10/2026", "08:00", 100, 500, 100),
            ("09/04/2026", "09/07/2026", "08:00", 200, 100, 200),
            ("11/20/2026", "11/23/2026", "09:00", 200, 100, 200),
            ("12/04/2026", "12/07/2026", "09:00", 100, 500, 100),
        ] {
            let start = utc_instant(start, hour).ok_or("invalid start")?;
            let end = utc_instant(end, hour).ok_or("invalid end")?;
            let expected = EventRates {
                experience,
                rapid_respawn: spawn == RAPID_RESPAWN_RATE,
                skill,
                ..EventRates::default()
            };
            assert_eq!(schedule.rates_at(start - 1), EventRates::default());
            assert_eq!(schedule.rates_at(start), expected);
            assert_eq!(schedule.rates_at(start).home_spawn_rate(), spawn);
            assert_eq!(schedule.rates_at(end - 1), expected);
            assert_eq!(schedule.rates_at(end), EventRates::default());
        }
        let start = utc_instant("10/04/2024", "08:00").ok_or("invalid start")?;
        let end = utc_instant("10/07/2024", "08:00").ok_or("invalid end")?;
        let expected = EventRates {
            loot: 200,
            ..EventRates::default()
        };
        assert_eq!(schedule.rates_at(start - 1), EventRates::default());
        assert_eq!(schedule.rates_at(start), expected);
        assert_eq!(schedule.rates_at(end - 1), expected);
        assert_eq!(schedule.rates_at(end), EventRates::default());
        Ok(())
    }

    #[test]
    fn crystal_double_loot_window_loads_the_donor_rate() -> Result<(), ScheduleError> {
        let schedule = Schedule::parse(SCHEDULE)?;
        let start = utc_instant("11/12/2024", "00:00").expect("donor start");
        let end = utc_instant("11/17/2024", "23:59:59").expect("donor end");
        assert_eq!(schedule.rates_at(start - 1), EventRates::default());
        let expected = EventRates {
            loot: 200,
            fast_exercise: true,
            forge_chance: 120,
            ..EventRates::default()
        };
        assert_eq!(schedule.rates_at(start), expected);
        assert_eq!(schedule.rates_at(end), expected);
        assert_eq!(schedule.rates_at(end + 1), EventRates::default());
        Ok(())
    }

    #[test]
    fn w05d_scaling_matches_the_donor_formulas() {
        assert_eq!(scale_gain(1_000, 200), 2_000);
        assert_eq!(scale_gain(333, 150), 499);
        assert_eq!(scale_gain(7, NEUTRAL_RATE), 7);
        assert_eq!(scale_respawn_delay_micros(60_000_000, 200), 30_000_000);
        assert_eq!(scale_respawn_delay_micros(60_000_000, 50), 120_000_000);
        assert_eq!(scale_respawn_delay_micros(1_500_000, 1_000), 1_000_000);
        assert_eq!(scale_respawn_delay_micros(500_000, NEUTRAL_RATE), 500_000);
        let _clock = test_clock::set(double_weekend(), START);
        assert_eq!(current_rates().spawn, 200);
    }
}

#[test]
fn dated_overload_selects_profile_and_expires() -> Result<(), ScheduleError> {
    let schedule = Schedule::parse(
        r#"{"events":[{"name":"Exaltation Overload","startdate":"01/01/2030","enddate":"01/01/2030","ingame":{"exaltation_overload":"october_2026"}}]}"#,
    )?;
    let rates = schedule.rates_at(1_893_456_000);
    assert!(rates.exaltation_overload);
    assert_eq!(
        rates.overload_profile,
        Some(ExaltationOverload::October2026)
    );
    assert_eq!(schedule.rates_at(1_893_456_000 - 1).overload_profile, None);
    Ok(())
}

/// Dated Tibia announcements. The two profiles share the Forge population
/// and XP rules but grant different additive combat chances.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ExaltationOverload {
    /// Tibia news 8634.
    #[serde(rename = "january_2026")]
    January2026,
    /// Tibia news 8947.
    #[serde(rename = "october_2026")]
    October2026,
}

// Keep these getters usable in const contexts. Rows follow the announcement order,
// with onslaught, ruse and transcendence chances in each row.
const OVERLOAD_PERMYRIAD: [[u16; 3]; 2] = {
    let mut json = ConstJson::new(include_str!(
        "../../../../content/encounters/event-schedule/overload-permyriad.json"
    ));
    let mut rows = [[0; 3]; 2];
    json.token(b'[');
    let mut row = 0;
    while row < rows.len() {
        json.element(row);
        json.token(b'[');
        let mut column = 0;
        while column < rows[row].len() {
            json.element(column);
            rows[row][column] = json.u16();
            column += 1;
        }
        json.token(b']');
        row += 1;
    }
    json.token(b']');
    json.finish();
    rows
};

#[test]
fn overload_permyriad_loads() -> Result<(), serde_json::Error> {
    let rows: [[u16; 3]; 2] = serde_json::from_str(include_str!(
        "../../../../content/encounters/event-schedule/overload-permyriad.json"
    ))?;
    assert_eq!(rows, OVERLOAD_PERMYRIAD);
    assert!(rows.iter().flatten().all(|chance| *chance <= 10_000));
    Ok(())
}

impl ExaltationOverload {
    const fn chances(self) -> [u16; 3] {
        match self {
            Self::January2026 => OVERLOAD_PERMYRIAD[0],
            Self::October2026 => OVERLOAD_PERMYRIAD[1],
        }
    }

    pub const fn onslaught_permyriad(self) -> u16 {
        self.chances()[0]
    }

    pub const fn ruse_permyriad(self) -> u16 {
        self.chances()[1]
    }

    pub const fn transcendence_permyriad(self) -> u16 {
        self.chances()[2]
    }
}
