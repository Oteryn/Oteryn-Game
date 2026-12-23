//! Shared-room puzzle effects: a timed tile swap, its close and requirement,
//! a room-wide ejection, source-form rules and stored-phase branches.
use super::{ActorKind, Callback, Position, Trigger};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most tiles one timed swap replaces.
pub const MAX_SWAP_TILES: usize = 256;
/// The most items one swapped tile lists.
pub const MAX_SWAP_ITEMS: usize = 8;
const MAX_SWAP_DURATION_MS: u32 = 3_600_000;
const MAX_EJECT_SPAN: u16 = 64;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SwapTile {
    pub position: Position,
    /// Appearance ids, bottom first. Without a leading ground the authored ground stays.
    pub items: Vec<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocked: bool,
}

/// Replaces the listed tiles for a bounded time; the authored map returns after it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TimedSwap {
    pub swap: String,
    pub duration_ms: u32,
    /// Refuse the whole callback while this swap is open instead of keeping it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refuse_while_open: bool,
    pub tiles: Vec<SwapTile>,
}

impl TimedSwap {
    fn valid(&self) -> bool {
        valid_name(&self.swap)
            && (1_000..=MAX_SWAP_DURATION_MS).contains(&self.duration_ms)
            && (1..=MAX_SWAP_TILES).contains(&self.tiles.len())
            && self
                .tiles
                .iter()
                .map(|tile| tile.position)
                .collect::<BTreeSet<_>>()
                .len()
                == self.tiles.len()
            && self.tiles.iter().all(|tile| {
                valid_floor(tile.position)
                    && (1..=MAX_SWAP_ITEMS).contains(&tile.items.len())
                    && tile.items.iter().all(|item| *item != 0)
            })
    }
}

/// Moves every player inside the single-floor rectangle to `destination`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EjectPlayers {
    pub minimum: Position,
    pub maximum: Position,
    pub destination: Position,
}

impl EjectPlayers {
    #[must_use]
    pub fn contains(&self, position: Position) -> bool {
        self.minimum.floor == position.floor
            && (self.minimum.x..=self.maximum.x).contains(&position.x)
            && (self.minimum.y..=self.maximum.y).contains(&position.y)
    }

    fn valid(&self) -> bool {
        valid_floor(self.minimum)
            && valid_floor(self.destination)
            && self.minimum.floor == self.maximum.floor
            && self
                .maximum
                .x
                .checked_sub(self.minimum.x)
                .is_some_and(|span| span < MAX_EJECT_SPAN)
            && self
                .maximum
                .y
                .checked_sub(self.minimum.y)
                .is_some_and(|span| span < MAX_EJECT_SPAN)
            && !self.contains(self.destination)
    }
}

fn valid_floor(position: Position) -> bool {
    (-15..=0).contains(&position.floor)
}

fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_/".contains(&b))
}

pub(super) fn valid(callback: &Callback) -> bool {
    let effects = &callback.effects;
    let puzzle = effects.timed_swap.is_some()
        || effects.timed_swap_close.is_some()
        || effects.eject_players.is_some();
    (!puzzle
        || (callback.actor_kind == ActorKind::Player
            && matches!(callback.trigger, Trigger::Use | Trigger::StepIn)
            && effects.scene.is_none()))
        && effects.timed_swap.as_ref().is_none_or(TimedSwap::valid)
        && effects.timed_swap_close.as_deref().is_none_or(valid_name)
        && effects.requires_swap.as_deref().is_none_or(valid_name)
        && effects
            .requires_form
            .is_none_or(|form| form != 0 && callback.selector.native.is_some())
        && effects
            .eject_players
            .as_ref()
            .is_none_or(EjectPlayers::valid)
        && effects
            .reset_to
            .is_none_or(|appearance| appearance != 0 && effects.reset_after_ms.is_some())
        && (!effects.storage_branch
            || (callback.actor_kind == ActorKind::Player
                && callback.trigger == Trigger::Use
                && !callback.storage.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::super::parse;
    use serde_json::{Value, json};

    fn row(key: &str, trigger: &str) -> Value {
        let at = json!({"x": 100, "y": 100, "floor": -7});
        json!({
            "key": key,
            "quest": "oteryn:quest.t15_puzzles",
            "trigger": trigger,
            "selector": {
                "position": at.clone(),
                "native": {"position": at, "appearance": 1629, "ordinal": 1}
            },
            "lever": null,
            "reversible": false,
            "passages": [],
            "teleport": null,
            "storage": [],
            "offerings": [],
            "return_on_failure": trigger == "step_in",
            "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/forgotten_knowledge/actions_plant.lua:1-2"]
        })
    }

    fn accepted(rows: &[Value]) -> bool {
        parse(&json!({"schema": 1, "callbacks": rows}).to_string()).is_ok()
    }

    fn step(effects: Value) -> Value {
        let mut step = row("oteryn:quest-callback/t15/step", "step_in");
        step["teleport"] = json!({"x": 120, "y": 100, "floor": -7});
        step["effects"] = effects;
        step
    }

    fn swap(duration_ms: u32, items: Value) -> Value {
        json!({"swap": "t15/bloom", "duration_ms": duration_ms, "tiles": [
            {"position": {"x": 101, "y": 100, "floor": -7}, "items": items}
        ]})
    }

    #[test]
    fn puzzle_effects_are_admitted_and_bounded() {
        let eject = json!({
            "minimum": {"x": 90, "y": 90, "floor": -7},
            "maximum": {"x": 110, "y": 110, "floor": -7},
            "destination": {"x": 120, "y": 100, "floor": -7}
        });
        assert!(accepted(&[step(json!({
            "timed_swap": swap(60_000, json!([775, 11108])),
            "timed_swap_close": "t15/other",
            "requires_swap": "t15/gate",
            "requires_form": 1629,
            "eject_players": eject.clone()
        }))]));
        assert!(!accepted(&[step(
            json!({"timed_swap": swap(999, json!([775]))})
        )]));
        assert!(!accepted(&[step(
            json!({"timed_swap": swap(3_600_001, json!([775]))})
        )]));
        assert!(!accepted(&[step(
            json!({"timed_swap": swap(1_000, json!([]))})
        )]));
        assert!(!accepted(&[step(json!({"requires_swap": "Bad Name"}))]));
        assert!(!accepted(&[step(json!({"reset_to": 1630}))]));
        let mut inside = eject;
        inside["destination"] = json!({"x": 100, "y": 100, "floor": -7});
        assert!(!accepted(&[step(json!({"eject_players": inside}))]));
    }

    #[test]
    fn storage_branches_share_a_selector_only_when_declared_and_disjoint() {
        let branch = |key: &str, minimum: i64, maximum: i64, declared: bool| {
            let mut row = row(key, "use");
            row["storage"] = json!([{"track": "oteryn:quest-progress/t15/stage",
                "minimum": minimum, "maximum": maximum, "set": 1}]);
            if declared {
                row["effects"] = json!({"storage_branch": true});
            }
            row
        };
        let pair = |declared, minimum| {
            [
                branch("oteryn:quest-callback/t15/right", 0, 0, declared),
                branch("oteryn:quest-callback/t15/wrong", minimum, 4, declared),
            ]
        };
        assert!(accepted(&pair(true, 1)));
        assert!(!accepted(&pair(false, 1)));
        assert!(!accepted(&pair(true, 0)));
    }
}
