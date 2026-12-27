//! Crystal `Monster:tryTeleportToPlayer` (lib/quests/soul_war.lua:1286-1351) for six Soul War monsters.

oteryn_gameplay_world::map::content_constants! {
    "../../../../content/encounters/soul-war-teleport.json",
    teleport_chance_percent: u32,
    search_range_tiles: u32,
    teleport_delay_ms: u64,
    cooldown_ms: u64,
}

use crate::bosses::rotten_blood::RoomPosition;
use oteryn_gameplay_quests::quest::soul_war::SoulWarState;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const TELEPORT_CHANCE_PERCENT: u32 = FACTS.teleport_chance_percent;
pub const SEARCH_RANGE_TILES: u32 = FACTS.search_range_tiles;
pub const TELEPORT_DELAY_MS: u64 = FACTS.teleport_delay_ms;
pub const COOLDOWN_MS: u64 = FACTS.cooldown_ms;

/// (creature key, line), sorted by key.
pub static TAINT_TELEPORT_MONSTERS: std::sync::LazyLock<[(&'static str, &'static str); 7]> =
    std::sync::LazyLock::new(|| {
        ZONES
            .lines
            .each_ref()
            .map(|(key, line)| (key.as_str(), line.as_str()))
    });

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Bounds {
    x: [i32; 2],
    y: [i32; 2],
    floor: i16,
}
impl Bounds {
    fn contains(&self, p: RoomPosition) -> bool {
        p.floor == self.floor
            && (self.x[0]..=self.x[1]).contains(&p.x)
            && (self.y[0]..=self.y[1]).contains(&p.y)
    }
}
struct Zones {
    lines: [(String, String); 7],
    hunting: [Vec<Bounds>; 16],
    safe: [Vec<Bounds>; 16],
}

/// Parses the large embedded content of this module before the node serves.
pub fn preload_content() {
    std::sync::LazyLock::force(&ZONES);
}

// Reuse the authored encounter. Its last six boxes are boss rooms, excluded here.
// A malformed embedded definition is a build defect.
#[allow(clippy::expect_used)]
static ZONES: std::sync::LazyLock<Zones> = std::sync::LazyLock::new(|| {
    let shard: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../content/encounters/definitions/encounters-00000-00107.json"
    ))
    .expect("encounter shard");
    let details = &shard["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|r| r["declaration"]["identity"]["key"] == "oteryn:encounter.soul_war_taint_zones")
        .expect("taint encounter")["authoring"]["profile"]["details"];
    let location = &details["anchors"]
        .as_array()
        .expect("anchors")
        .iter()
        .find(|a| a["key"] == "soul_war_taint_zones")
        .expect("taint zones")["location"];
    fn by_floor<const N: usize>(boxes: [Bounds; N]) -> [Vec<Bounds>; 16] {
        let mut floors = std::array::from_fn(|_| Vec::new());
        for bounds in boxes {
            let floor = usize::try_from(bounds.floor).expect("nonnegative zone floor");
            floors[floor].push(bounds);
        }
        floors
    }
    let boxes = location["boxes"].as_array().expect("zone boxes");
    let (hunting, rooms) = boxes.split_at(17);
    assert_eq!(rooms.len(), 6);
    let hunting = by_floor::<17>(std::array::from_fn(|i| {
        Bounds::deserialize(&hunting[i]).expect("hunting bounds")
    }));
    let mut lines: Vec<_> = details["rules"]
        .as_array()
        .expect("rules")
        .iter()
        .filter(|r| {
            r["key"]
                .as_str()
                .is_some_and(|k| k.ends_with("_taint_teleport"))
        })
        .map(|r| {
            (
                format!(
                    "oteryn:creature.{}",
                    r["trigger"]["each"].as_str().expect("monster")
                ),
                r["actions"][0]["say"].as_str().expect("line").to_owned(),
            )
        })
        .collect();
    lines.sort_unstable();
    Zones {
        lines: lines.try_into().expect("seven teleport lines"),
        hunting,
        safe: by_floor::<5>(
            serde::Deserialize::deserialize(&location["minus"]).expect("safe bounds"),
        ),
    }
});

#[must_use]
pub fn teleport_line(creature_key: &str) -> Option<&'static str> {
    TAINT_TELEPORT_MONSTERS
        .binary_search_by_key(&creature_key, |(key, _)| key)
        .ok()
        .map(|index| TAINT_TELEPORT_MONSTERS[index].1)
}

/// PARTIAL wiring entry point for the later live think-loop packet.
#[must_use]
pub fn has_teleport_taint(state: SoulWarState, now_seconds: i64) -> bool {
    state.taint_count(now_seconds) >= 1
}

#[must_use]
pub fn in_soul_war_hunting_zone(position: RoomPosition) -> bool {
    let Ok(floor) = usize::try_from(position.floor) else {
        return false;
    };
    ZONES
        .hunting
        .get(floor)
        .is_some_and(|boxes| boxes.iter().any(|b| b.contains(position)))
        && !ZONES.safe[floor].iter().any(|b| b.contains(position))
}

#[test]
fn taint_box_bounds_are_ordered() {
    assert!(
        ZONES
            .hunting
            .iter()
            .chain(&ZONES.safe)
            .flatten()
            .all(|b| b.x[0] <= b.x[1] && b.y[0] <= b.y[1])
    );
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TeleportCandidate {
    pub actor: u64,
    pub position: RoomPosition,
    pub has_teleport_taint: bool,
    pub in_boss_zone: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaintTeleportMagic {
    MortArea,
    Teleport,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaintTeleportEffect {
    Magic {
        position: RoomPosition,
        effect: TaintTeleportMagic,
    },
    Say {
        monster: u64,
        text: &'static str,
    },
    Teleport {
        monster: u64,
        destination: RoomPosition,
    },
}

/// Facts the caller reads when a pending teleport falls due. None means the monster or player no longer exists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DueFacts {
    pub monster_position: RoomPosition,
    pub player_position: RoomPosition,
    pub destination_allows_teleport: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TaintTeleportRefusal {
    InvalidRoll,
}

#[derive(Clone, Debug)]
struct Pending {
    monster: u64,
    player: u64,
    text: &'static str,
    due_ms: u64,
}

#[derive(Clone, Debug, Default)]
pub struct TaintTeleportOwner {
    cooldowns: BTreeMap<u64, u64>,
    pending: Vec<Pending>,
}

impl TaintTeleportOwner {
    /// Original deadline of the next retained source continuation.
    #[must_use]
    pub fn next_pending_due_ms(&self) -> Option<u64> {
        self.pending.iter().map(|pending| pending.due_ms).min()
    }

    /// Data for preparing current facts for eligible callbacks only.
    pub fn pending_pairs_through(
        &self,
        eligible_through_ms: u64,
        now_ms: u64,
    ) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.pending
            .iter()
            .filter(move |pending| {
                pending.due_ms <= eligible_through_ms && pending.due_ms <= now_ms
            })
            .map(|pending| (pending.monster, pending.player))
    }

    #[must_use]
    pub fn advance(
        &mut self,
        now_ms: u64,
        facts: impl FnMut(u64, u64) -> Option<DueFacts>,
        player_online: impl FnMut(u64) -> bool,
    ) -> Vec<TaintTeleportEffect> {
        self.advance_through(now_ms, now_ms, facts, player_online)
    }

    pub fn think(
        &mut self,
        monster: u64,
        creature_key: &str,
        position: RoomPosition,
        now_ms: u64,
        candidates: &[TeleportCandidate],
        mut roll: impl FnMut() -> u32,
    ) -> Result<Vec<TaintTeleportEffect>, TaintTeleportRefusal> {
        let Some(text) = teleport_line(creature_key) else {
            return Ok(Vec::new());
        };
        let rolled = roll();
        if !(1..=100).contains(&rolled) {
            return Err(TaintTeleportRefusal::InvalidRoll);
        }
        if rolled > TELEPORT_CHANCE_PERCENT {
            return Ok(Vec::new());
        }

        let mut farthest = 0_u32;
        let mut picked: Option<&TeleportCandidate> = None;
        for candidate in candidates {
            let distance = position
                .x
                .abs_diff(candidate.position.x)
                .max(position.y.abs_diff(candidate.position.y));
            if candidate.position.floor == position.floor
                && distance <= SEARCH_RANGE_TILES
                && candidate.has_teleport_taint
                && (in_soul_war_hunting_zone(candidate.position) || candidate.in_boss_zone)
                && distance > 0
                && (distance > farthest
                    || (distance == farthest
                        && picked.is_none_or(|previous| candidate.actor < previous.actor)))
            {
                farthest = distance;
                picked = Some(candidate);
            }
        }
        let Some(candidate) = picked else {
            return Ok(Vec::new());
        };
        if self
            .cooldowns
            .get(&candidate.actor)
            .is_some_and(|until| *until > now_ms)
            || self
                .pending
                .iter()
                .any(|pending| pending.player == candidate.actor)
        {
            return Ok(Vec::new());
        }

        self.pending.push(Pending {
            monster,
            player: candidate.actor,
            text,
            due_ms: now_ms.saturating_add(TELEPORT_DELAY_MS),
        });
        Ok(vec![
            TaintTeleportEffect::Magic {
                position,
                effect: TaintTeleportMagic::MortArea,
            },
            TaintTeleportEffect::Magic {
                position: candidate.position,
                effect: TaintTeleportMagic::MortArea,
            },
        ])
    }

    /// The cutoff selects original callbacks; `now_ms` remains the actual
    /// execution clock for cooldowns and is never replaced by a deadline.
    #[must_use]
    pub fn advance_through(
        &mut self,
        eligible_through_ms: u64,
        now_ms: u64,
        mut facts: impl FnMut(u64, u64) -> Option<DueFacts>,
        _player_online: impl FnMut(u64) -> bool,
    ) -> Vec<TaintTeleportEffect> {
        let mut effects = Vec::new();
        let mut index = 0;
        while index < self.pending.len() {
            if self.pending[index].due_ms > now_ms
                || self.pending[index].due_ms > eligible_through_ms
            {
                index += 1;
                continue;
            }
            let pending = self.pending.remove(index);
            if let Some(facts) = facts(pending.monster, pending.player)
                && facts.destination_allows_teleport
            {
                // Accepted SW-3 Q1a: only a successful move starts cooldown.
                self.cooldowns
                    .insert(pending.player, now_ms.saturating_add(COOLDOWN_MS));
                effects.extend([
                    TaintTeleportEffect::Say {
                        monster: pending.monster,
                        text: pending.text,
                    },
                    TaintTeleportEffect::Magic {
                        position: facts.monster_position,
                        effect: TaintTeleportMagic::Teleport,
                    },
                    TaintTeleportEffect::Teleport {
                        monster: pending.monster,
                        destination: facts.player_position,
                    },
                    TaintTeleportEffect::Magic {
                        position: facts.player_position,
                        effect: TaintTeleportMagic::Teleport,
                    },
                ]);
            }
        }
        self.cooldowns.retain(|_, clear_at| *clear_at > now_ms);
        effects
    }

    #[must_use]
    pub fn cooldown_active(&self, player: u64) -> bool {
        // The accepted action blocks another pending move as well as cooldown.
        self.cooldowns.contains_key(&player)
            || self.pending.iter().any(|pending| pending.player == player)
    }
}

#[cfg(test)]
#[path = "soul_war_taint_teleport_tests.rs"]
mod tests;
