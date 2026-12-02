//! The spawn family of the World Bundle (format v3, format document §13; CREATURE-AI-0 §6.1).
//!
//! One payload holds every realizable spawn source of the World: a creature table, then the
//! sources ascending by key, each with its points in source order. All integers are LEB128
//! varints unless noted. The writer and the reader apply the same [`validate`], so the writer
//! never writes what the reader rejects.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use crate::Error;
use crate::bundle::Extent;
use crate::sector::{Reader, TileLimits, put, put_text};

/// `CREATUREAI0-RL-01`: spawn points per World map.
pub const MAX_POINTS: usize = 131_072;
/// `CREATUREAI0-RL-02`: spawn sources per World map.
pub const MAX_SOURCES: usize = 65_536;
/// `CREATUREAI0-RL-03`: points per spawn source.
pub const MAX_POINTS_PER_SOURCE: usize = 64;
/// `CREATUREAI0-RL-13`: respawn delay, in milliseconds.
pub const MIN_RESPAWN_MS: u32 = 1_000;
pub const MAX_RESPAWN_MS: u32 = 86_400_000;
/// Longest source or creature key, in bytes.
pub const MAX_KEY_BYTES: usize = 128;
/// Largest raw spawn payload: derived from the three counts above and [`MAX_KEY_BYTES`]
/// (65,536 keys of 128 bytes plus 131,072 points of at most 16 bytes is under 11 MiB).
pub const MAX_RAW_BYTES: usize = 16 << 20;

// A zero delay introduces an extended point payload. Tags 1 and 2 are boss policies.
const WEIGHTED_POINT_TAG: u8 = 3;

const KEY_LIMITS: TileLimits = TileLimits {
    max_entries: 0,
    max_text_bytes: MAX_KEY_BYTES,
};

/// The spawn period of a creature definition (`spawn_eligibility.period`). A point whose
/// creature has another period than `All` is compiled and is outside the activation set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Period {
    All,
    Night,
}

impl Period {
    fn byte(self) -> u8 {
        self as u8
    }

    fn from_byte(byte: u8) -> Result<Self, Error> {
        match byte {
            0 => Ok(Self::All),
            1 => Ok(Self::Night),
            other => Err(Error::Format(format!("spawn period {other} is unknown"))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Direction {
    North,
    East,
    South,
    West,
}

impl Direction {
    fn byte(self) -> u8 {
        self as u8
    }

    fn from_byte(byte: u8) -> Result<Self, Error> {
        match byte {
            0 => Ok(Self::North),
            1 => Ok(Self::East),
            2 => Ok(Self::South),
            3 => Ok(Self::West),
            other => Err(Error::Format(format!("spawn direction {other} is unknown"))),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Creature {
    /// The creature definition key, e.g. `oteryn:creature.rat`.
    pub key: String,
    pub period: Period,
}

/// BOSS-RAID-0 §5: a boss has one durable scheduling policy. Chance is an exact
/// ratio in [0, 1]; no floating point value crosses the content boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum BossPolicy {
    Respawn { min_s: u64, max_s: u64 },
    AtReset { chance: BossChance },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BossChance {
    pub numerator: u64,
    pub denominator: u64,
}

impl BossPolicy {
    /// The largest interval must also fit a portable database millisecond timestamp.
    pub fn validate(self) -> Result<(), Error> {
        let valid = match self {
            Self::Respawn { min_s, max_s } => {
                min_s > 0 && min_s <= max_s && max_s <= (i64::MAX / 1000) as u64
            }
            Self::AtReset { chance } => {
                chance.denominator > 0
                    && chance.numerator <= chance.denominator
                    && chance.denominator <= i64::MAX as u64
            }
        };
        check(valid, "invalid boss spawn policy")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    /// Index into the creature table.
    pub creature: u32,
    pub x: u16,
    pub y: u16,
    pub direction: Direction,
    pub respawn_ms: u32,
    pub boss_policy: Option<BossPolicy>,
    /// Weighted alternatives share a cell within a source, in authored row order.
    pub weight: Option<NonZeroU32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub key: String,
    /// Native floor of the centre and of every point.
    pub floor: i8,
    pub x: u16,
    pub y: u16,
    pub points: Vec<Point>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// Strictly ascending by key.
    pub creatures: Vec<Creature>,
    /// Strictly ascending by key; the points of a source keep their authored order.
    pub sources: Vec<Source>,
}

impl Table {
    pub fn point_count(&self) -> usize {
        self.sources.iter().map(|source| source.points.len()).sum()
    }
}

fn check(ok: bool, what: &str) -> Result<(), Error> {
    if ok {
        Ok(())
    } else {
        Err(Error::Format(what.into()))
    }
}

fn limit(ok: bool, what: &str) -> Result<(), Error> {
    if ok {
        Ok(())
    } else {
        Err(Error::Limit(what.into()))
    }
}

fn key_ok(key: &str) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY_BYTES && key.bytes().all(|b| (0x21..=0x7E).contains(&b))
}

/// Checks a table against the World extent and the `CREATUREAI0-RL-*` rows.
pub fn validate(table: &Table, world: &Extent) -> Result<(), Error> {
    limit(
        table.sources.len() <= MAX_SOURCES,
        "spawn sources over RL-02",
    )?;
    limit(
        table.creatures.len() <= MAX_POINTS,
        "more spawn creatures than RL-01 points",
    )?;
    check(
        table.creatures.iter().all(|c| key_ok(&c.key))
            && table.creatures.windows(2).all(|p| p[0].key < p[1].key),
        "spawn creatures are not valid, ascending and unique",
    )?;
    check(
        table.sources.iter().all(|s| key_ok(&s.key))
            && table.sources.windows(2).all(|p| p[0].key < p[1].key),
        "spawn sources are not valid, ascending and unique",
    )?;
    let mut points = 0usize;
    for source in &table.sources {
        limit(
            source.points.len() <= MAX_POINTS_PER_SOURCE,
            "spawn points per source over RL-03",
        )?;
        check(!source.points.is_empty(), "spawn source without points")?;
        points += source.points.len();
        limit(points <= MAX_POINTS, "spawn points over RL-01")?;
        check(
            world.floors.binary_search(&source.floor).is_ok(),
            "spawn source floor outside the World",
        )?;
        let mut weighted = BTreeMap::<_, BTreeSet<_>>::new();
        for point in &source.points {
            if point.weight.is_some() {
                check(point.boss_policy.is_none(), "weighted boss spawn")?;
                check(
                    weighted
                        .entry((point.x, point.y))
                        .or_default()
                        .insert(point.creature),
                    "duplicate creature in weighted spawn cell",
                )?;
            }
            check(
                (point.creature as usize) < table.creatures.len(),
                "spawn creature index out of range",
            )?;
            check(
                world.contains(point.x, point.y, source.floor),
                "spawn point outside the World",
            )?;
            match point.boss_policy {
                Some(policy) => {
                    policy.validate()?;
                    check(point.respawn_ms == 0, "boss uses ordinary respawn delay")?;
                }
                None => limit(
                    (MIN_RESPAWN_MS..=MAX_RESPAWN_MS).contains(&point.respawn_ms),
                    "respawn delay outside RL-13",
                )?,
            }
        }
        if !weighted.is_empty() {
            check(
                weighted.values().all(|choices| choices.len() >= 2),
                "weighted spawn cell requires at least two choices",
            )?;
            check(
                source.points.iter().all(|point| {
                    point.weight.is_some() || !weighted.contains_key(&(point.x, point.y))
                }),
                "weighted and fixed spawns share a source cell",
            )?;
        }
    }
    Ok(())
}

fn zigzag(delta: i32) -> u64 {
    ((delta << 1) ^ (delta >> 31)) as u32 as u64
}

fn unzigzag(value: u64) -> i64 {
    (value >> 1) as i64 ^ -((value & 1) as i64)
}

/// Encodes a table. The caller has validated it.
pub fn encode(table: &Table) -> Vec<u8> {
    encode_with_floors(table, crate::bundle::FloorEncoding::Signed)
}

pub(crate) fn encode_with_floors(table: &Table, floors: crate::bundle::FloorEncoding) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, table.creatures.len() as u64);
    for creature in &table.creatures {
        put_text(&mut out, &creature.key);
        out.push(creature.period.byte());
    }
    put(&mut out, table.sources.len() as u64);
    for source in &table.sources {
        put_text(&mut out, &source.key);
        out.push(floors.encode(source.floor));
        put(&mut out, source.x.into());
        put(&mut out, source.y.into());
        put(&mut out, source.points.len() as u64);
        for point in &source.points {
            put(&mut out, point.creature.into());
            put(&mut out, zigzag(i32::from(point.x) - i32::from(source.x)));
            put(&mut out, zigzag(i32::from(point.y) - i32::from(source.y)));
            out.push(point.direction.byte());
            if let Some(weight) = point.weight {
                put(&mut out, 0);
                out.push(WEIGHTED_POINT_TAG);
                put(&mut out, point.respawn_ms.into());
                put(&mut out, weight.get().into());
                continue;
            }
            put(&mut out, point.respawn_ms.into());
            match point.boss_policy {
                Some(BossPolicy::Respawn { min_s, max_s }) => {
                    out.push(1);
                    put(&mut out, min_s);
                    put(&mut out, max_s);
                }
                Some(BossPolicy::AtReset { chance }) => {
                    out.push(2);
                    put(&mut out, chance.numerator);
                    put(&mut out, chance.denominator);
                }
                None => {}
            }
        }
    }
    out
}

/// Decodes and validates a payload. Every count is checked against the bytes left before
/// anything is reserved for it, since each element needs at least one byte.
pub fn decode(raw: &[u8], world: &Extent) -> Result<Table, Error> {
    decode_with_floors(raw, world, crate::bundle::FloorEncoding::Signed)
}

pub(crate) fn decode_with_floors(
    raw: &[u8],
    world: &Extent,
    floors: crate::bundle::FloorEncoding,
) -> Result<Table, Error> {
    let mut r = Reader { buf: raw, pos: 0 };
    let left = |r: &Reader<'_>| r.buf.len() - r.pos;
    let count = |r: &mut Reader<'_>, max: usize, what: &str| -> Result<usize, Error> {
        let n = r.bounded(max as u64, what)? as usize;
        check(n <= left(r), "spawn payload is truncated")?;
        Ok(n)
    };
    let creature_count = count(&mut r, MAX_POINTS, "spawn creature count")?;
    let mut creatures = Vec::with_capacity(creature_count);
    for _ in 0..creature_count {
        let key = r.text(KEY_LIMITS)?;
        creatures.push(Creature {
            key,
            period: Period::from_byte(r.byte()?)?,
        });
    }
    let source_count = count(&mut r, MAX_SOURCES, "spawn source count")?;
    let mut sources = Vec::with_capacity(source_count);
    let mut points = 0usize;
    for _ in 0..source_count {
        let key = r.text(KEY_LIMITS)?;
        let floor = floors.decode(r.byte()?)?;
        let (x, y) = (r.u16("spawn centre x")?, r.u16("spawn centre y")?);
        let n = count(&mut r, MAX_POINTS_PER_SOURCE, "spawn points per source")?;
        points += n;
        limit(points <= MAX_POINTS, "spawn points over RL-01")?;
        let mut list = Vec::with_capacity(n);
        for _ in 0..n {
            let creature = r.bounded(u64::from(u32::MAX), "spawn creature index")? as u32;
            let at = |centre: u16, delta: u64| -> Result<u16, Error> {
                i64::from(centre)
                    .checked_add(unzigzag(delta))
                    .and_then(|value| u16::try_from(value).ok())
                    .ok_or_else(|| Error::Format("spawn point outside the u16 plane".into()))
            };
            let px = at(x, r.varint()?)?;
            let py = at(y, r.varint()?)?;
            let direction = Direction::from_byte(r.byte()?)?;
            let mut respawn_ms = r.bounded(u64::from(u32::MAX), "respawn delay")? as u32;
            let mut weight = None;
            let boss_policy = if respawn_ms == 0 {
                match r.byte()? {
                    1 => Some(BossPolicy::Respawn {
                        min_s: r.varint()?,
                        max_s: r.varint()?,
                    }),
                    2 => Some(BossPolicy::AtReset {
                        chance: BossChance {
                            numerator: r.varint()?,
                            denominator: r.varint()?,
                        },
                    }),
                    WEIGHTED_POINT_TAG => {
                        respawn_ms =
                            r.bounded(u64::from(MAX_RESPAWN_MS), "weighted respawn delay")? as u32;
                        let value = r.bounded(u64::from(u32::MAX), "spawn weight")? as u32;
                        weight = Some(
                            NonZeroU32::new(value)
                                .ok_or_else(|| Error::Format("zero spawn weight".into()))?,
                        );
                        None
                    }
                    _ => return Err(Error::Format("unknown extended spawn point tag".into())),
                }
            } else {
                None
            };
            list.push(Point {
                boss_policy,
                weight,
                creature,
                x: px,
                y: py,
                direction,
                respawn_ms,
            });
        }
        sources.push(Source {
            key,
            floor,
            x,
            y,
            points: list,
        });
    }
    check(r.pos == raw.len(), "bytes after the spawn payload")?;
    let table = Table { creatures, sources };
    validate(&table, world)?;
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_rejects_extreme_coordinate_deltas() {
        let world = Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-7],
        };
        for axis in 0..2 {
            for delta in [u64::MAX - 1, u64::MAX, 131_070, 131_071] {
                let mut raw = Vec::new();
                put(&mut raw, 1);
                put_text(&mut raw, "rat");
                raw.push(0);
                put(&mut raw, 1);
                put_text(&mut raw, "source");
                raw.push((-7i8) as u8);
                put(&mut raw, 1);
                put(&mut raw, 1);
                put(&mut raw, 1);
                put(&mut raw, 0);
                put(&mut raw, if axis == 0 { delta } else { 0 });
                put(&mut raw, if axis == 1 { delta } else { 0 });
                raw.push(0);
                put(&mut raw, 1_000);
                assert!(matches!(decode(&raw, &world), Err(Error::Format(_))));
            }
        }
    }
}
