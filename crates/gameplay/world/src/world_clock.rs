//! LOOP-CLOCK-1: the World's Tibian clock and light (WORLD-INTERACTION-0 §11).
//!
//! One clock per World: the Tibian minute is a pure function of a UTC time fact and the World's
//! `world_clock_epoch_utc_ms`, so every channel of a World agrees without sending the clock to
//! another. The caller supplies the time fact (the input's or tick's recorded UTC time,
//! SIM-DETERMINISM-01 §15); only `now_utc_ms` reads the wall clock, once per process. The wire
//! payload is `oteryn_protocol_oteryn::world_clock`.

oteryn_gameplay_world_change::content_constants! {
    "../../../../content/cosmetics/mount-light.json",
    mount_lights: [(u32,u8,u8); 4],
}

use crate::foundation::WorldId;
use oteryn_gameplay_node_files::secure_file::{self, FileClass, FileError};
use oteryn_gameplay_quests::quest::world_callbacks::light_period::{self, Period};
use oteryn_protocol_oteryn::world_clock::{TIBIAN_MINUTES_PER_DAY, WorldClock};
use oteryn_simulation_determinism::GameplayDecisionRoot;

/// D1190: retained World-config input, never current session/owner authority. The only
/// constructor reads the actual checked Secret file; there is no raw-seed/default constructor.
/// Intentionally non-Clone, with no secret-bearing Debug implementation.
pub struct RetainedWorldConfig {
    world: WorldId,
    root: GameplayDecisionRoot,
    clock_identity: String,
    clock: WorldClockSource,
    policy_revision: String,
}

impl std::fmt::Debug for RetainedWorldConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RetainedWorldConfig")
            .field("world", &self.world)
            .field("seed", &"<redacted>")
            .field("clock_identity", &self.clock_identity)
            .field("clock", &self.clock)
            .field("policy_revision", &self.policy_revision)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldConfigError {
    SeedFile(FileError),
    SeedLength,
    ClockIdentity,
    ClockEpoch,
    PolicyRevision,
}

/// Borrowed read data for exactly one retained World. It never proves current ownership,
/// policy liveness, clock-fact provenance or permission to offer/publish weather.
pub struct WorldConfigRead<'a> {
    pub root: &'a GameplayDecisionRoot,
    pub clock_identity: &'a str,
    pub clock: WorldClockSource,
    pub policy_revision: &'a str,
}

impl RetainedWorldConfig {
    /// Called by the node composition with `[world]` and the single existing
    /// `readiness.world_policy_revision`. Ownership is checked against the current process UID.
    pub fn load_checked_secret(
        world: WorldId,
        seed_file: &std::path::Path,
        clock_identity: &str,
        clock_epoch_utc_ms: u64,
        policy_revision: &str,
    ) -> Result<Self, WorldConfigError> {
        let token = |value: &str| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
        };
        if !token(clock_identity) {
            return Err(WorldConfigError::ClockIdentity);
        }
        if !clock_epoch_utc_ms.is_multiple_of(3_600_000) {
            return Err(WorldConfigError::ClockEpoch);
        }
        if !token(policy_revision) {
            return Err(WorldConfigError::PolicyRevision);
        }
        let bytes = secure_file::read_checked(
            seed_file,
            FileClass::Secret,
            secure_file::effective_uid(),
            32,
        )
        .map_err(WorldConfigError::SeedFile)?;
        let seed: [u8; 32] = bytes.try_into().map_err(|_| WorldConfigError::SeedLength)?;
        Ok(Self {
            world,
            root: GameplayDecisionRoot::from_bytes(seed),
            clock_identity: clock_identity.to_owned(),
            clock: WorldClockSource::new(clock_epoch_utc_ms),
            policy_revision: policy_revision.to_owned(),
        })
    }

    /// D1190: another World cannot read this seed/clock/policy binding.
    pub fn read(&self, world: WorldId) -> Option<WorldConfigRead<'_>> {
        (self.world == world).then_some(WorldConfigRead {
            root: &self.root,
            clock_identity: &self.clock_identity,
            clock: self.clock,
            policy_revision: &self.policy_revision,
        })
    }
}

/// `WORLDINT0-RL-16`: real milliseconds per Tibian minute.
pub const TIBIAN_MINUTE_MS: u64 = 2_500;
/// `WORLDINT0-RL-17`: the light level at night and by day, and the light color.
pub const NIGHT_LIGHT_LEVEL: u8 = 40;
pub const DAY_LIGHT_LEVEL: u8 = 250;
pub const LIGHT_COLOR: u8 = 215;

/// The light level and color of a ridden mount, by its look type (Crystal 201189f8
/// data/XML/mounts.xml, the `light` children). Every other mount gives no light.
pub const fn mount_light(look_type: u32) -> Option<(u8, u8)> {
    let mut i = 0;
    while i < FACTS.mount_lights.len() {
        let (look, level, color) = FACTS.mount_lights[i];
        if look_type == look {
            return Some((level, color));
        }
        i += 1;
    }
    None
}

/// The brightest of an actor's light sources. A later source wins only when it is brighter
/// (Crystal src/creatures/players/player.cpp `getCreatureLight`).
pub fn brightest_light(
    sources: impl IntoIterator<Item = Option<(u8, Option<u8>)>>,
) -> Option<(u8, u8)> {
    sources
        .into_iter()
        .flatten()
        .filter(|(level, _)| *level != 0)
        .reduce(|best, next| if next.0 > best.0 { next } else { best })
        .map(|(level, color)| (level, color.unwrap_or(LIGHT_COLOR)))
}
/// `WORLDINT0-RL-17`: the light step of 7 per 4 Tibian minutes, and the sunrise (06:00) and
/// sunset (17:30) starts, in Tibian minutes.
const LIGHT_STEP: u32 = 7;
const LIGHT_STEP_MINUTES: u32 = 4;
pub const SUNRISE_START: u32 = 360;
const DAY_START: u32 = 480;
pub const SUNSET_START: u32 = 1_050;
const NIGHT_START: u32 = 1_170;
/// `WORLDINT0-RL-18`: at most one `WORLD_CLOCK` delta per session in this many milliseconds.
pub const MIN_DELTA_INTERVAL_MS: u64 = 10_000;

/// CLOCK-1: the World clock epoch while no World ruleset carries `world_clock_epoch_utc_ms`: the
/// Unix epoch, a whole UTC hour (§11.1).
pub const DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS: u64 = 0;

/// The process's UTC time fact in milliseconds (§11.2), normalized onto the monotonic owner clock:
/// the wall clock is read once, on the first call, and every later fact is that reading plus the
/// monotonic time since it. A wall-clock adjustment therefore never moves the World clock, and
/// the facts never go backward. `None` when the wall clock cannot be read.
pub fn now_utc_ms() -> Option<u64> {
    static ANCHOR: std::sync::OnceLock<Option<(u64, std::time::Instant)>> =
        std::sync::OnceLock::new();
    let (utc_ms, at) = (*ANCHOR.get_or_init(|| {
        let elapsed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        Some((
            u64::try_from(elapsed.as_millis()).ok()?,
            std::time::Instant::now(),
        ))
    }))?;
    let elapsed = u64::try_from(at.elapsed().as_millis()).ok()?;
    #[cfg(feature = "qualification-clock")]
    let elapsed = elapsed.checked_add(qualification_offset_ms())?;
    utc_ms.checked_add(elapsed)
}
/// Additional elapsed time in a disposable qualification build. Production builds
/// do not compile this file input. Atomic replacement and a retained maximum keep
/// transient file errors or stale reads from moving either owner clock backward.
#[cfg(feature = "qualification-clock")]
pub fn qualification_offset_ms() -> u64 {
    static OFFSET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let offset = std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0);
    OFFSET
        .fetch_max(offset, std::sync::atomic::Ordering::Relaxed)
        .max(offset)
}

const TIBIAN_HOUR_MINUTES: u32 = 60;

/// §11.3: the World light level at a Tibian minute of the day. Panics never; a minute outside the
/// day is reduced modulo the day.
pub fn light_level(minute: u32) -> u8 {
    let minute = minute % TIBIAN_MINUTES_PER_DAY;
    let (night, day) = (u32::from(NIGHT_LIGHT_LEVEL), u32::from(DAY_LIGHT_LEVEL));
    let level = match minute {
        SUNRISE_START..DAY_START => {
            (night + LIGHT_STEP * ((minute - SUNRISE_START) / LIGHT_STEP_MINUTES + 1)).min(day)
        }
        DAY_START..SUNSET_START => day,
        SUNSET_START..NIGHT_START => day
            .saturating_sub(LIGHT_STEP * ((minute - SUNSET_START) / LIGHT_STEP_MINUTES + 1))
            .max(night),
        _ => night,
    };
    // Both bounds are u8 values, so the level always fits.
    u8::try_from(level).unwrap_or(DAY_LIGHT_LEVEL)
}

/// The light period after sunset has reached night and before sunrise begins.
pub fn is_night(minute: u32) -> bool {
    in_world_time(minute, NIGHT_START, SUNRISE_START)
}

/// §11.5: `is_day`, 06:00 to 18:00.
pub fn is_day(minute: u32) -> bool {
    (SUNRISE_START..SUNSET_START + 30).contains(&(minute % TIBIAN_MINUTES_PER_DAY))
}

/// Crystal game.cpp:9144–9151 includes 18:00 in daytime for monster respawns.
pub fn is_spawn_day_at_utc(now: Option<u64>) -> Option<bool> {
    WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS)
        .tibian_minute(now?)
        .map(|minute| is_day(minute) || minute == SUNSET_START + 30)
}

/// The dusk-to-dawn occurrence on the World clock, keyed by the UTC hour
/// containing its dawn. A skipped sunrise still changes the occurrence.
pub fn dusk_night_occurrence_at_utc(utc_ms: u64) -> Option<u64> {
    // The World clock's epochs are whole real hours. Dusk and the following midnight
    // share an occurrence even though their UTC hour changes.
    const DAY_MS: u64 = TIBIAN_MINUTES_PER_DAY as u64 * TIBIAN_MINUTE_MS;
    let minute = utc_ms % DAY_MS / TIBIAN_MINUTE_MS;
    let hour = utc_ms / DAY_MS;
    if minute >= u64::from(SUNSET_START) {
        Some(hour + 1)
    } else if minute < u64::from(SUNRISE_START) {
        Some(hour)
    } else {
        None
    }
}

/// §11.5: the `world_time {from_minute, to_minute}` predicate on a Tibian minute; the range is
/// inclusive of `from`, exclusive of `to`, and wraps over midnight when `from > to`. An empty
/// range (`from == to`) never holds.
pub fn in_world_time(minute: u32, from_minute: u32, to_minute: u32) -> bool {
    let minute = minute % TIBIAN_MINUTES_PER_DAY;
    match from_minute.cmp(&to_minute) {
        std::cmp::Ordering::Less => (from_minute..to_minute).contains(&minute),
        std::cmp::Ordering::Greater => minute >= from_minute || minute < to_minute,
        std::cmp::Ordering::Equal => false,
    }
}

/// The World's clock: its epoch only. The default epoch is a whole UTC hour, so Tibian midnight
/// falls on each full real hour (§11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldClockSource {
    epoch_utc_ms: u64,
}

impl WorldClockSource {
    pub fn new(epoch_utc_ms: u64) -> Self {
        Self { epoch_utc_ms }
    }

    /// Read the absolute elapsed time from this clock's retained epoch. Unlike the Tibian
    /// minute, this value does not wrap at midnight. The caller supplies the recorded UTC
    /// fact; no wall clock or fallback epoch is consulted here.
    ///
    /// This arithmetic read does not prove World-config provenance. In particular, the
    /// legacy epoch-zero clock at the transport caller is not a weather binding (D1025).
    pub fn absolute_elapsed_ms(&self, recorded_utc_ms: u64) -> Option<u64> {
        recorded_utc_ms.checked_sub(self.epoch_utc_ms)
    }

    /// §11.2: `floor((t - epoch) / 2,500 ms) mod 1,440`. `None` before the epoch.
    pub fn tibian_minute(&self, now_utc_ms: u64) -> Option<u32> {
        let elapsed = self.absolute_elapsed_ms(now_utc_ms)?;
        u32::try_from((elapsed / TIBIAN_MINUTE_MS) % u64::from(TIBIAN_MINUTES_PER_DAY)).ok()
    }

    pub fn light_period(&self, now_utc_ms: u64) -> Option<Period> {
        Some(match self.tibian_minute(now_utc_ms)? {
            SUNRISE_START..DAY_START => Period::Sunrise,
            DAY_START..SUNSET_START => Period::Day,
            SUNSET_START..NIGHT_START => Period::Sunset,
            _ => Period::Night,
        })
    }

    /// Project all light-period callbacks onto the tiles loaded by this Channel.
    pub fn project_light_period(
        &self,
        base: &crate::map::WorldBase,
        facts: &crate::map::facts::BundleFacts,
        now_utc_ms: u64,
    ) -> Result<(), String> {
        let Some(period) = self.light_period(now_utc_ms) else {
            return Ok(());
        };
        let mut result = Ok(());
        for item in light_period::shared_items()? {
            let pos = crate::map::overlay::TilePos {
                x: item.position.x,
                y: item.position.y,
                floor: item.position.floor,
            };
            if base.tile(pos.x, pos.y, pos.floor).is_some()
                && !facts.project_light_period_item(pos, item.appearance, period == item.period, 0)
            {
                result = Err(format!(
                    "light-period projection refused for {}",
                    item.callback
                ));
            }
        }
        result
    }

    /// The wire payload at a time fact; `None` before the epoch.
    pub fn reading(&self, now_utc_ms: u64) -> Option<WorldClock> {
        let minute = self.tibian_minute(now_utc_ms)?;
        Some(WorldClock {
            tibian_minute: u16::try_from(minute).ok()?,
            light_level: light_level(minute),
            light_color: LIGHT_COLOR,
        })
    }
}

/// Decides when a session's `WORLD_CLOCK` delta is due: when the light level changes and at each
/// Tibian hour, at most one per `MIN_DELTA_INTERVAL_MS`. The snapshot at admission, reconnect and
/// channel transfer is `WorldClockSource::reading` and calls `reset`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorldClockDeltaPacer {
    last: Option<(WorldClock, u64)>,
}

impl WorldClockDeltaPacer {
    /// Records the snapshot just sent at `now_utc_ms`.
    pub fn reset(&mut self, snapshot: WorldClock, now_utc_ms: u64) {
        self.last = Some((snapshot, now_utc_ms));
    }

    /// The delta to send at `now_utc_ms`, if any. Nothing is due before a snapshot was recorded.
    pub fn due(&mut self, source: &WorldClockSource, now_utc_ms: u64) -> Option<WorldClock> {
        let (previous, sent_at) = self.last?;
        let current = source.reading(now_utc_ms)?;
        let elapsed = now_utc_ms.checked_sub(sent_at)?;
        let new_hour = u32::from(current.tibian_minute) / TIBIAN_HOUR_MINUTES
            != u32::from(previous.tibian_minute) / TIBIAN_HOUR_MINUTES
            || elapsed >= u64::from(TIBIAN_MINUTES_PER_DAY) * TIBIAN_MINUTE_MS;
        let changed = current.light_level != previous.light_level || new_hour;
        if !changed || elapsed < MIN_DELTA_INTERVAL_MS {
            return None;
        }
        self.last = Some((current, now_utc_ms));
        Some(current)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn q115_night_cycle_keys_dusk_and_midnight_to_one_occurrence_and_ends_at_dawn() {
        let day_ms = u64::from(TIBIAN_MINUTES_PER_DAY) * TIBIAN_MINUTE_MS;
        let dusk = u64::from(SUNSET_START) * TIBIAN_MINUTE_MS;
        let dawn = u64::from(SUNRISE_START) * TIBIAN_MINUTE_MS;
        assert_eq!(dusk_night_occurrence_at_utc(dusk - 1), None);
        assert_eq!(dusk_night_occurrence_at_utc(dusk), Some(1));
        assert_eq!(dusk_night_occurrence_at_utc(day_ms), Some(1));
        assert_eq!(dusk_night_occurrence_at_utc(day_ms + dawn - 1), Some(1));
        assert_eq!(dusk_night_occurrence_at_utc(day_ms + dawn), None);
        assert_eq!(dusk_night_occurrence_at_utc(day_ms + dusk), Some(2));
    }

    const HOUR_MS: u64 = 3_600_000;

    #[cfg(feature = "qualification-clock")]
    #[test]
    fn qualification_clock_file_advances_and_never_rewinds()
    -> Result<(), Box<dyn std::error::Error>> {
        const PROBE: &str = "OTERYN_QUALIFICATION_CLOCK_PROBE";
        if std::env::var_os(PROBE).is_some() {
            let path = std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE").ok_or("clock file")?;
            let before = now_utc_ms().ok_or("UTC clock")?;
            assert_eq!(qualification_offset_ms(), 0);
            std::fs::write(&path, "75000")?;
            let after = now_utc_ms().ok_or("advanced UTC clock")?;
            assert!(after >= before + 75_000);
            assert_eq!(qualification_offset_ms(), 75_000);
            std::fs::write(&path, "0")?;
            assert_eq!(qualification_offset_ms(), 75_000);
            std::fs::write(&path, "incomplete")?;
            assert_eq!(qualification_offset_ms(), 75_000);
            assert!(now_utc_ms().ok_or("retained UTC clock")? >= after);
            return Ok(());
        }
        // A child process isolates the environment and the monotonic singleton
        // from other tests, without changing process environment in Rust.
        let path =
            std::env::current_dir()?.join(format!(".qualification-clock-{}", std::process::id()));
        std::fs::write(&path, "0")?;
        let status = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "world_clock::tests::qualification_clock_file_advances_and_never_rewinds",
                "--nocapture",
            ])
            .env(PROBE, "1")
            .env("OTERYN_QUALIFICATION_CLOCK_FILE", &path)
            .status();
        std::fs::remove_file(path)?;
        assert!(status?.success());
        Ok(())
    }

    #[test]
    fn the_utc_fact_is_anchored_once_and_never_goes_backward() {
        let first = now_utc_ms().expect("utc fact");
        let second = now_utc_ms().expect("utc fact");
        assert!(second >= first);
        assert!(first > 0);
    }

    #[test]
    fn minute_is_a_pure_function_of_the_epoch() {
        let source = WorldClockSource::new(5 * HOUR_MS);
        assert_eq!(source.absolute_elapsed_ms(5 * HOUR_MS - 1), None);
        assert_eq!(source.absolute_elapsed_ms(5 * HOUR_MS), Some(0));
        assert_eq!(source.absolute_elapsed_ms(6 * HOUR_MS), Some(HOUR_MS));
        assert_eq!(
            source.absolute_elapsed_ms(u64::MAX),
            Some(u64::MAX - 5 * HOUR_MS)
        );
        assert_eq!(source.tibian_minute(5 * HOUR_MS - 1), None);
        assert_eq!(source.tibian_minute(5 * HOUR_MS), Some(0));
        assert_eq!(source.tibian_minute(5 * HOUR_MS + 2_499), Some(0));
        assert_eq!(source.tibian_minute(5 * HOUR_MS + 2_500), Some(1));
        // 150 s per Tibian hour; one Tibian day per real hour, wrapping to midnight.
        assert_eq!(source.tibian_minute(5 * HOUR_MS + 150_000), Some(60));
        assert_eq!(source.tibian_minute(6 * HOUR_MS - 1), Some(1_439));
        assert_eq!(source.tibian_minute(6 * HOUR_MS), Some(0));
        assert!(source.tibian_minute(u64::MAX).is_some());
    }

    #[test]
    fn light_follows_the_registered_curve() {
        for (minute, level) in [
            (0, 40),
            (359, 40),
            (360, 47),
            (363, 47),
            (364, 54),
            (479, 250),
            (480, 250),
            (1_049, 250),
            (1_050, 243),
            (1_053, 243),
            (1_054, 236),
            (1_169, 40),
            (1_170, 40),
            (1_439, 40),
        ] {
            assert_eq!(light_level(minute), level, "minute {minute}");
        }
        // Sunrise reaches the day level without overshoot and never drops below night.
        assert!((0..1_440).all(|m| (40..=250).contains(&light_level(m))));
        assert_eq!(light_level(360 + 4 * 28), 243);
        assert_eq!(light_level(360 + 4 * 29), 250);
    }

    #[test]
    fn day_and_world_time_predicates() {
        assert!(!is_day(359) && is_day(360) && is_day(1_079) && !is_day(1_080));
        assert!(in_world_time(100, 60, 200));
        assert!(!in_world_time(200, 60, 200));
        // Wraps over midnight.
        assert!(in_world_time(1_430, 1_380, 60) && in_world_time(30, 1_380, 60));
        assert!(!in_world_time(600, 1_380, 60));
        assert!(!in_world_time(5, 7, 7));
    }

    #[test]
    fn reading_carries_minute_light_and_color() {
        let source = WorldClockSource::new(0);
        let reading = source.reading(480 * TIBIAN_MINUTE_MS).expect("reading");
        assert_eq!(
            reading,
            WorldClock {
                tibian_minute: 480,
                light_level: 250,
                light_color: 215
            }
        );
        assert_eq!(WorldClockSource::new(HOUR_MS).reading(0), None);
    }

    #[test]
    fn deltas_follow_light_changes_and_hours_at_most_every_ten_seconds() {
        let source = WorldClockSource::new(0);
        let mut pacer = WorldClockDeltaPacer::default();
        // Nothing is due before a snapshot.
        assert_eq!(pacer.due(&source, 0), None);
        let at = |minute: u64| minute * TIBIAN_MINUTE_MS;
        pacer.reset(source.reading(at(100)).expect("reading"), at(100));
        // Night is flat inside an hour: no change, nothing due.
        assert_eq!(pacer.due(&source, at(110)), None);
        // A new Tibian hour (minute 120) is due although the level is unchanged.
        let hour = pacer.due(&source, at(120)).expect("hour");
        assert_eq!(hour.tibian_minute, 120);
        assert_eq!(pacer.due(&source, at(121)), None);

        // Sunrise changes the level every 4 minutes (10 s); the cap never delays that step.
        pacer.reset(source.reading(at(360)).expect("reading"), at(360));
        assert_eq!(pacer.due(&source, at(363)), None);
        assert_eq!(pacer.due(&source, at(364)).expect("step").light_level, 54);
        // The same reading is not due twice, and a hand-back inside the cap is held.
        assert_eq!(pacer.due(&source, at(364)), None);
        pacer.reset(source.reading(at(364)).expect("reading"), at(364));
        assert_eq!(pacer.due(&source, at(364) + 9_999), None);
        assert!(pacer.due(&source, at(368)).is_some());
    }
}

#[cfg(test)]
mod light_period_tests {
    use super::*;

    #[test]
    fn a_lit_mount_shines_until_a_brighter_source_and_other_mounts_stay_dark() {
        let blazebringer = mount_light(376).map(|(level, color)| (level, Some(color)));
        assert_eq!(brightest_light([None, None, blazebringer]), Some((7, 198)));
        assert_eq!(
            brightest_light([Some((6, None)), Some((8, None)), blazebringer]),
            Some((8, LIGHT_COLOR))
        );
        // An equal light does not replace the one before it.
        assert_eq!(
            brightest_light([Some((7, None)), None, blazebringer]),
            Some((7, LIGHT_COLOR))
        );
        assert_eq!(mount_light(0), None);
        assert_eq!(mount_light(374), None);
        assert_eq!(brightest_light([Some((0, None)), None, None]), None);
    }

    #[test]
    fn light_period_boundaries_wrap_and_respect_the_world_epoch() {
        let epoch = 3_600_000;
        let source = WorldClockSource::new(epoch);
        assert_eq!(source.light_period(epoch - 1), None);
        for (minute, period) in [
            (0, Period::Night),
            (SUNRISE_START - 1, Period::Night),
            (SUNRISE_START, Period::Sunrise),
            (DAY_START - 1, Period::Sunrise),
            (DAY_START, Period::Day),
            (SUNSET_START - 1, Period::Day),
            (SUNSET_START, Period::Sunset),
            (NIGHT_START - 1, Period::Sunset),
            (NIGHT_START, Period::Night),
            (TIBIAN_MINUTES_PER_DAY, Period::Night),
        ] {
            assert_eq!(
                source.light_period(epoch + u64::from(minute) * TIBIAN_MINUTE_MS),
                Some(period)
            );
        }
    }
}
