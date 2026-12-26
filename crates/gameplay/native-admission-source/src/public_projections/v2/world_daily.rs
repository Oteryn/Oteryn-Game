//! G-12 World daily snapshot: the current boost interval, its bounded history and
//! the fixed-calendar raids that already fired in it (accepted revision 3).
use serde::{Deserialize, Serialize};

/// PUBPROJ-WORLD-DAILY-REQUEST-BYTES (10077).
pub const REQUEST_BYTES: usize = 131_072;
/// PUBPROJ-WORLD-DAILY-HISTORY (10078).
pub const MAX_HISTORY: usize = 32;
/// PUBPROJ-WORLD-DAILY-RAIDS (10079).
pub const MAX_RAIDS: usize = 256;
/// PUBPROJ-WORLD-DAILY-HISTORY-WINDOW (10080); UTC elapsed coverage, not reset length.
pub const HISTORY_SECONDS: u64 = 30 * 86_400;
/// PUBPROJ-WORLD-DAILY-BOOST-KEY-BYTES (10081).
pub const BOOST_KEY_BYTES: usize = 255;
/// PUBPROJ-WORLD-DAILY-RAID-KEY-BYTES (10082).
pub const RAID_KEY_BYTES: usize = 128;
/// A raid slot that Game did not commit. Never replaced by a derived time.
pub const SLOT_UNAVAILABLE: &str = "unavailable";
pub const MAX_SECONDS: u64 = 9_223_372_036_854_775;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    pub reset_epoch: String,
    pub effective_from: String,
    pub effective_until: String,
    pub creature_key: String,
    pub boss_key: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaidState {
    Running,
    Done,
    Cancelled,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Raid {
    pub raid_key: String,
    pub started_at: String,
    pub scheduled_at: String,
    pub state: RaidState,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Daily {
    pub reset_epoch: String,
    pub effective_from: String,
    pub effective_until: String,
    pub creature_key: String,
    pub boss_key: String,
    pub history_complete_from: String,
    pub history: Vec<History>,
    pub raids: Vec<Raid>,
}
fn decimal(value: &str, max: u64) -> Option<u64> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| *n <= max && n.to_string() == value)
}
fn seconds(value: &str) -> Option<u64> {
    decimal(value, MAX_SECONDS)
}
/// Whether `value` is a legal slot of an occurrence that started at `started`.
fn slot(value: &str, from: u64, started: u64) -> bool {
    value == SLOT_UNAVAILABLE || seconds(value).is_some_and(|at| (from..=started).contains(&at))
}
fn key(value: &str, bound: usize) -> bool {
    !value.is_empty()
        && value.len() <= bound
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":._/-".contains(&b))
}
impl Daily {
    /// No current clock is inferred here: the durable revision's observation is
    /// immutable on retries. The SQL producer owns calendar/DST/source evidence.
    pub(super) fn valid(&self, observed: i64) -> bool {
        let (Some(epoch), Some(from), Some(until), Some(floor), Ok(observed)) = (
            decimal(&self.reset_epoch, u64::MAX),
            seconds(&self.effective_from),
            seconds(&self.effective_until),
            seconds(&self.history_complete_from),
            u64::try_from(observed),
        ) else {
            return false;
        };
        if from >= until
            || observed < from
            || observed >= until
            || floor > from
            || floor < from.saturating_sub(HISTORY_SECONDS)
            || !key(&self.creature_key, BOOST_KEY_BYTES)
            || !key(&self.boss_key, BOOST_KEY_BYTES)
            || self.history.len() > MAX_HISTORY
            || self.raids.len() > MAX_RAIDS
        {
            return false;
        }
        let mut newer_epoch = epoch;
        let mut newer_from = from;
        for h in &self.history {
            let (Some(e), Some(start), Some(end)) = (
                decimal(&h.reset_epoch, u64::MAX),
                seconds(&h.effective_from),
                seconds(&h.effective_until),
            ) else {
                return false;
            };
            if e >= newer_epoch
                || start < floor
                || start >= end
                || end > newer_from
                || !key(&h.creature_key, BOOST_KEY_BYTES)
                || !key(&h.boss_key, BOOST_KEY_BYTES)
            {
                return false;
            }
            newer_epoch = e;
            newer_from = start;
        }
        let mut preceding: Option<(u64, &str)> = None;
        for r in &self.raids {
            let Some(at) = seconds(&r.started_at) else {
                return false;
            };
            if !key(&r.raid_key, RAID_KEY_BYTES)
                || at < from
                || at >= until
                || at > observed
                || !slot(&r.scheduled_at, from, at)
                || preceding.is_some_and(|prior| prior >= (at, r.raid_key.as_str()))
            {
                return false;
            }
            preceding = Some((at, &r.raid_key));
        }
        true
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "contract golden payloads and bounded synthetic records"
)]
mod tests {
    use super::super::{
        Activation, Body, Facts, Family, Snapshot, WatermarkFamily, decode_watermark, encode,
        encode_watermark, publication_supported,
    };
    use super::*;
    use crate::descriptor::Operation;
    use std::time::Duration;

    const AUTHORITY: &str = "oteryn:game:primary";
    macro_rules! golden {
        ($name:literal) => {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../docs/contracts/fixtures/public-projections/",
                $name,
                "_v2.json"
            ))
        };
    }
    const FULL: &str = golden!("world_daily");

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Envelope {
        contract_version: u8,
        operation: String,
        source_authority: String,
        world_id: String,
        projection_epoch: String,
        projection_revision: String,
        source_observed_at: String,
        daily: Vec<Daily>,
    }
    fn parse(raw: &str) -> Result<Snapshot, serde_json::Error> {
        let e: Envelope = serde_json::from_str(raw)?;
        assert_eq!(
            (e.contract_version, e.operation.as_str()),
            (2, "PublishWorldDailyV2")
        );
        assert_eq!(e.source_authority, AUTHORITY);
        Ok(Snapshot {
            subject: e.world_id,
            world_id: String::new(),
            projection_epoch: e.projection_epoch.parse().unwrap(),
            projection_revision: e.projection_revision.parse().unwrap(),
            source_observed_at: e.source_observed_at.parse().unwrap(),
            body: Body::WorldDaily(e.daily),
        })
    }
    fn full() -> (Daily, i64) {
        let snapshot = parse(FULL).unwrap();
        let Body::WorldDaily(mut rows) = snapshot.body else {
            unreachable!()
        };
        (rows.remove(0), snapshot.source_observed_at)
    }
    fn refuses(change: impl FnOnce(&mut Daily)) {
        let (mut daily, observed) = full();
        assert!(daily.valid(observed));
        change(&mut daily);
        assert!(!daily.valid(observed), "{daily:?}");
    }

    #[test]
    fn world_daily_wire_matches_the_contract_goldens() {
        for raw in [
            FULL,
            golden!("world_daily_withdrawn"),
            golden!("world_daily_invalid_conflict"),
        ] {
            let snapshot = parse(raw).unwrap();
            assert_eq!(encode(AUTHORITY, &snapshot).unwrap(), raw);
        }
        // Same pair, other content: valid bytes that the consumer answers with 409.
        let (first, second) = (
            parse(FULL).unwrap(),
            parse(golden!("world_daily_invalid_conflict")).unwrap(),
        );
        assert_eq!(first.projection_revision, second.projection_revision);
        assert_ne!(first.body, second.body);
        assert!(parse(golden!("world_daily_invalid_types")).is_err());
        assert_eq!(
            Operation::PublishWorldDailyV2.path(),
            "/internal/v2/game-public/world-daily"
        );
    }

    #[test]
    fn world_daily_watermark_matches_the_contract_goldens() {
        let raw = golden!("world_daily_watermark");
        assert_eq!(
            decode_watermark(raw.as_bytes()).unwrap(),
            WatermarkFamily::WorldDaily
        );
        assert!(decode_watermark(golden!("world_daily_invalid_watermark").as_bytes()).is_err());
        let facts = Facts {
            projection_epoch: 2,
            oldest_undelivered_ms: None,
            now_ms: 1_790_003_623_000,
        };
        let sent =
            encode_watermark(AUTHORITY, Family::WorldDaily, facts, Duration::from_secs(3)).unwrap();
        assert_eq!(sent, raw);
    }

    #[test]
    fn world_daily_leaves_the_process_only_under_its_own_flag() {
        let on = Activation {
            world_daily: true,
            ..Activation::default()
        };
        let others = Activation {
            character_skills: true,
            character_achievements: true,
            character_equipment: true,
            character_outfit: true,
            character_online_sessions: true,
            world_daily_kills: true,
            world_daily: false,
        };
        for (operation, body) in [
            (Operation::PublishWorldDailyV2, FULL),
            (
                Operation::PublishPublicProjectionWatermarkV2,
                golden!("world_daily_watermark"),
            ),
        ] {
            assert!(publication_supported(operation, body, on));
            assert!(!publication_supported(operation, body, others));
            assert!(!publication_supported(
                operation,
                body,
                Activation::default()
            ));
        }
        assert!(Family::WorldDaily.publishable(on));
        assert!(!Family::WorldDaily.publishable(others));
    }

    #[test]
    fn world_daily_slots_are_exact_or_unavailable() {
        for slot in ["1790000000", "1790001800", "unavailable"] {
            let (mut daily, observed) = full();
            daily.raids[0].scheduled_at = slot.into();
            assert!(daily.valid(observed), "{slot}");
        }
        for slot in [
            "1789999999",
            "1790001801",
            "",
            "Unavailable",
            "1790001800.5",
            "01790001800",
        ] {
            refuses(|daily| daily.raids[0].scheduled_at = slot.into());
        }
    }

    #[test]
    fn world_daily_refuses_facts_outside_the_interval_and_its_coverage() {
        // Raids: before the interval, after the observation, unordered, repeated.
        refuses(|daily| {
            daily.raids[0].scheduled_at = SLOT_UNAVAILABLE.into();
            daily.raids[0].started_at = "1789999999".into();
        });
        refuses(|daily| daily.raids[1].started_at = "1790003611".into());
        refuses(|daily| daily.raids.swap(0, 1));
        refuses(|daily| daily.raids[1] = daily.raids[0].clone());
        refuses(|daily| daily.raids[0].raid_key = "raid orc".into());
        // Interval: empty, ended at the observation.
        refuses(|daily| daily.effective_until = daily.effective_from.clone());
        refuses(|daily| daily.effective_until = "1790003610".into());
        // Coverage: after the current start, older than 30 days, above an entry.
        refuses(|daily| daily.history_complete_from = "1790000001".into());
        refuses(|daily| daily.history_complete_from = "1787407999".into());
        refuses(|daily| daily.history_complete_from = "1789913601".into());
        // History: overlap, epoch order.
        refuses(|daily| daily.history[0].effective_until = "1790000001".into());
        refuses(|daily| daily.history[0].reset_epoch = "42".into());
        refuses(|daily| daily.boss_key = String::new());
        let (mut daily, observed) = full();
        daily.history.clear();
        daily.history_complete_from = daily.effective_from.clone();
        assert!(daily.valid(observed), "no older coverage is a legal claim");
        daily.reset_epoch = "0".into();
        assert!(daily.valid(observed), "the first epoch of a World is zero");
    }

    #[test]
    fn world_daily_bounds_are_inclusive_and_never_truncated() {
        let (template, observed) = full();
        let from = 1_790_000_000_u64;
        let key = |n: usize, bound: usize| format!("{n:0>bound$}");
        let mut daily = template.clone();
        daily.reset_epoch = u64::MAX.to_string();
        daily.creature_key = key(0, BOOST_KEY_BYTES);
        daily.boss_key = key(0, BOOST_KEY_BYTES);
        daily.history_complete_from = (from - HISTORY_SECONDS).to_string();
        daily.history = (1..=MAX_HISTORY as u64)
            .map(|n| History {
                reset_epoch: (u64::MAX - n).to_string(),
                effective_from: (from - n * 81_000).to_string(),
                effective_until: (from - (n - 1) * 81_000).to_string(),
                creature_key: key(0, BOOST_KEY_BYTES),
                boss_key: key(0, BOOST_KEY_BYTES),
            })
            .collect();
        daily.raids = (0..MAX_RAIDS)
            .map(|n| Raid {
                raid_key: key(n, RAID_KEY_BYTES),
                started_at: from.to_string(),
                scheduled_at: SLOT_UNAVAILABLE.into(),
                state: RaidState::Cancelled,
            })
            .collect();
        let mut snapshot = parse(FULL).unwrap();
        snapshot.body = Body::WorldDaily(vec![daily.clone()]);
        let wire = encode(AUTHORITY, &snapshot).unwrap();
        assert!(wire.len() <= REQUEST_BYTES);
        assert_eq!(parse(&wire).unwrap().body, snapshot.body);

        let mut over = daily.clone();
        over.raids.push(Raid {
            raid_key: key(MAX_RAIDS, RAID_KEY_BYTES),
            ..daily.raids[0].clone()
        });
        assert!(!over.valid(observed));
        let mut over = daily.clone();
        let last = from - 32 * 81_000;
        over.history.push(History {
            reset_epoch: (u64::MAX - 33).to_string(),
            effective_from: (from - HISTORY_SECONDS).to_string(),
            effective_until: last.min(from - HISTORY_SECONDS + 1).to_string(),
            ..daily.history[0].clone()
        });
        assert!(!over.valid(observed));
        let mut over = daily.clone();
        over.creature_key.push('0');
        assert!(!over.valid(observed));
        let mut over = daily;
        over.raids[MAX_RAIDS - 1].raid_key.push('0');
        assert!(!over.valid(observed));
        snapshot.body = Body::WorldDaily(vec![template.clone(), template]);
        assert!(encode(AUTHORITY, &snapshot).is_err());
    }
}
