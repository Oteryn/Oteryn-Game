//! Authored memberships and save transitions for the shared Shadowthorn phase.
type Key = &'static str;
crate::content_constants! {
    "../../../../content/encounters/world-changes/thornfire.json",
    restored: u8,
    burning: u8,
    bog: u16,
    filled_bucket: u16,
    empty_bucket: u16,
    firefighter_goal: u32,
    overseer: Key,
    wolf: Key,
    wolf_pads: [(u16,u16,i8); 4],
    fires: [u16; 13],
    reignition_ms: [i64; 2],
}

use crate::variants::{distinct_positions, valid_position, valid_spawn};
use serde::Deserialize;
use std::sync::OnceLock;

pub const RESTORED: u8 = FACTS.restored;
pub const BURNING: u8 = FACTS.burning;
pub const BOG: u16 = FACTS.bog;
pub const FILLED_BUCKET: u16 = FACTS.filled_bucket;
pub const EMPTY_BUCKET: u16 = FACTS.empty_bucket;
pub const FIREFIGHTER_GOAL: u32 = FACTS.firefighter_goal;
pub const OVERSEER: &str = FACTS.overseer;
pub const WOLF: &str = FACTS.wolf;
pub const WOLF_PADS: [Position; 4] = FACTS.wolf_pads;
pub type Position = (u16, u16, i8);
pub type Home = (Position, String, u64);

#[derive(Deserialize)]
pub struct Membership {
    extinguishing_goal: u64,
    normal: Vec<Home>,
    burning: Vec<Home>,
    pub stations: Vec<(Position, u16)>,
}

pub fn membership() -> Option<&'static Membership> {
    static DATA: OnceLock<Option<Membership>> = OnceLock::new();
    DATA.get_or_init(|| {
        let data: Membership = serde_json::from_str(include_str!(
            "../../../../content/encounters/world-changes/thornfire-membership.json"
        ))
        .ok()?;
        let valid_homes = |homes: &[Home]| {
            (1..64).contains(&homes.len())
                && distinct_positions(homes.iter().map(|home| home.0))
                && homes
                    .iter()
                    .all(|(_, creature, delay)| valid_spawn(creature, *delay))
        };
        (valid_homes(&data.normal)
            && valid_homes(&data.burning)
            && data.extinguishing_goal > 0
            && (1..=1024).contains(&data.stations.len())
            && data
                .stations
                .iter()
                .all(|(at, appearance)| valid_position(*at) && *appearance > 0)
            && data.stations.windows(2).all(|pair| pair[0] < pair[1]))
        .then_some(data)
    })
    .as_ref()
}

impl Membership {
    pub fn homes(&self, stage: u8) -> &[Home] {
        match stage {
            RESTORED => &self.normal,
            BURNING => &self.burning,
            _ => &[],
        }
    }

    pub fn home_ordinal(&self, position: Position, creature: &str) -> Option<u8> {
        let ordinal = self
            .normal
            .iter()
            .position(|(at, key, _)| *at == position && key == creature)?;
        u8::try_from(ordinal).ok()
    }

    pub fn station(&self, position: Position, appearance: u16) -> bool {
        self.stations.binary_search(&(position, appearance)).is_ok()
    }

    pub fn tile_stations(&self, position: Position) -> impl Iterator<Item = u16> + '_ {
        let start = self.stations.partition_point(|(at, _)| *at < position);
        self.stations[start..]
            .iter()
            .take_while(move |(at, _)| *at == position)
            .map(|(_, id)| *id)
    }
}

/// A cohort carries the original home even when native collision requires a nearby spawn.
pub fn home_credit(cohort: &str, creature: &str) -> Option<u8> {
    let ordinal: u8 = cohort.strip_prefix("thornfire.home.")?.parse().ok()?;
    let (_, authored, _) = membership()?.normal.get(usize::from(ordinal))?;
    (authored == creature).then_some(ordinal)
}

pub fn home_bit(ordinal: u8) -> Option<u64> {
    (usize::from(ordinal) < membership()?.normal.len()).then(|| 1_u64 << ordinal)
}

pub fn valid_progress(stage: u8, counts: [u64; 3]) -> bool {
    counts[2] == 0
        && match stage {
            RESTORED => {
                counts[1] == 0
                    && membership().is_some_and(|data| counts[0] >> data.normal.len() == 0)
            }
            BURNING => counts[0] == 0,
            _ => false,
        }
}

pub fn at_save(stage: u8, counts: [u64; 3]) -> u8 {
    let Some(data) = membership() else {
        return RESTORED;
    };
    match stage {
        RESTORED if counts[0] == (1_u64 << data.normal.len()) - 1 => BURNING,
        BURNING if counts[1] < data.extinguishing_goal => BURNING,
        _ => RESTORED,
    }
}

pub fn placement(bytes: &[u8], appearance: u32) -> Option<(Position, u16)> {
    let bytes: &[u8; 40] = bytes.try_into().ok()?;
    let key = u64::from_be_bytes(bytes[32..].try_into().ok()?);
    let floor = ((key >> 8) & 255) as i8;
    if key >> 48 != 0 || !(0..=15).contains(&floor) || key & 255 > 63 {
        return None;
    }
    Some((
        ((key >> 32) as u16, (key >> 16) as u16, floor),
        u16::try_from(appearance).ok()?,
    ))
}

pub fn station_output(stage: u8, material: u16, appearance: u16) -> Option<u16> {
    match (stage, material, appearance) {
        (RESTORED | BURNING, EMPTY_BUCKET, BOG) => Some(FILLED_BUCKET),
        (BURNING, FILLED_BUCKET, id) if FACTS.fires.contains(&id) => Some(EMPTY_BUCKET),
        _ => None,
    }
}

/// Reignition is anchored to the committed save, with a retry after the next boundary.
pub fn reignition_delay(save_ms: i64, now_ms: i64) -> Option<i64> {
    FACTS
        .reignition_ms
        .into_iter()
        .filter_map(|delay| save_ms.checked_add(delay)?.checked_sub(now_ms))
        .find(|delay| *delay > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counter::{CounterError, CounterKind, CounterState, Credit, Parameters};

    #[test]
    fn thornfire_uses_distinct_homes_and_world_fire_credit_at_save() -> Result<(), CounterError> {
        let kind = CounterKind::Thornfire;
        let roster = membership().ok_or(CounterError::InvalidState)?;
        let parameters = Parameters::default();
        let first = CounterState::new(kind, 1, false);
        let first_credit = first.credit(kind, Credit::Kill(0), &parameters, 0)?;
        assert_eq!(
            first_credit.credit(kind, Credit::Kill(0), &parameters, 0)?,
            first_credit
        );
        assert_eq!(
            first_credit.at_save(kind, 2, false, &parameters, 0)?.stage,
            RESTORED
        );
        assert_eq!(
            first.credit(kind, Credit::Extinguished, &parameters, 0),
            Err(CounterError::InvalidCredit)
        );
        let mut cleared = first;
        for (position, creature, _) in roster.homes(RESTORED) {
            let ordinal = roster
                .home_ordinal(*position, creature)
                .ok_or(CounterError::InvalidState)?;
            let cohort = format!("thornfire.home.{ordinal}");
            assert_eq!(home_credit(&cohort, creature), Some(ordinal));
            assert_eq!(home_credit(&cohort, WOLF), None);
            cleared = cleared.credit(kind, Credit::Kill(ordinal), &parameters, 0)?;
        }
        let burning = cleared.at_save(kind, 2, false, &parameters, 0)?;
        assert_eq!(burning.stage, BURNING);
        assert_eq!(
            burning.at_save(kind, 3, false, &parameters, 0)?.stage,
            BURNING
        );
        let mut extinguished = burning;
        for _ in 0..roster.extinguishing_goal {
            extinguished = extinguished.credit(kind, Credit::Extinguished, &parameters, 0)?;
        }
        assert_eq!(
            extinguished.at_save(kind, 2, false, &parameters, 0)?,
            extinguished
        );
        assert_eq!(
            extinguished.at_save(kind, 3, false, &parameters, 0)?.stage,
            RESTORED
        );
        Ok(())
    }

    #[test]
    fn thornfire_reignition_and_bucket_follow_the_committed_phase() {
        assert_eq!(reignition_delay(100, 101), Some(28_799_999));
        assert_eq!(reignition_delay(100, 28_800_100), Some(28_800_000));
        assert_eq!(reignition_delay(100, 57_600_100), None);
        assert_eq!(station_output(0, EMPTY_BUCKET, BOG), None);
        assert_eq!(
            station_output(RESTORED, EMPTY_BUCKET, BOG),
            Some(FILLED_BUCKET)
        );
        assert_eq!(station_output(RESTORED, FILLED_BUCKET, 5063), None);
        assert_eq!(
            station_output(BURNING, FILLED_BUCKET, 5063),
            Some(EMPTY_BUCKET)
        );
    }
}
