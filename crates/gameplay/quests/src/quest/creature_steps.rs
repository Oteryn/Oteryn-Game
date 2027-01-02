//! Objects that react to a named creature stepping on them, and objects that toggle by
//! themselves: the `creature_step` and `timed_toggle` rows of `content/quests/mechanic-tables`.
//! No row of these kinds is needed.
use super::mechanic_tables;
use super::step_hazards::on_map;
use super::world_callbacks::{Harm, Position};
use serde::Deserialize;
use std::collections::BTreeSet;

const MAX_POSITIONS: usize = 256;
const MAX_OUTCOMES: usize = 8;
const MAX_RADIUS: u8 = 6;
const MAX_RESET_MS: u32 = 3_600_000;

/// The object turns into `appearance` and back after a time drawn between both bounds.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Becomes {
    pub appearance: u16,
    pub minimum_ms: u32,
    pub maximum_ms: u32,
}

/// One of the drawn outcomes. An outcome without a transform, effect and harm does nothing.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepOutcome {
    pub weight: u8,
    #[serde(default)]
    pub becomes: Option<Becomes>,
    /// The magic effect on the entered tile.
    #[serde(default)]
    pub effect: Option<u16>,
    /// The hit; its effect shows on every tile it reaches. No resistance lowers it.
    #[serde(default)]
    pub harm: Option<Harm>,
    /// 0 hits the creature that stepped. Else the hit reaches the first creature of every tile
    /// within this many steps, players included.
    #[serde(default)]
    pub radius: u8,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureStep {
    pub key: String,
    pub creature: String,
    /// The tile must show this object or ground.
    pub appearance: u16,
    /// The placed object carries this action id.
    #[serde(default)]
    pub action: Option<u16>,
    /// An object with this action id does not react.
    #[serde(default)]
    pub except_action: Option<u16>,
    #[serde(default)]
    pub positions: Vec<Position>,
    pub outcomes: Vec<StepOutcome>,
    pub sources: Vec<String>,
}

impl StepOutcome {
    fn valid(&self) -> bool {
        self.weight != 0
            && self.radius <= MAX_RADIUS
            && (self.radius == 0 || self.harm.is_some())
            && self.effect.is_none_or(|effect| (1..=255).contains(&effect))
            && self.harm.is_none_or(|harm| harm.valid())
            && self.becomes.is_none_or(|becomes| {
                becomes.appearance != 0
                    && becomes.minimum_ms >= 1_000
                    && becomes.minimum_ms <= becomes.maximum_ms
                    && becomes.maximum_ms <= MAX_RESET_MS
            })
    }
}

impl CreatureStep {
    /// Whether this object of the entered tile reacts, before its action ids are read.
    #[must_use]
    pub fn reacts(&self, position: Position, appearance: u16) -> bool {
        self.appearance == appearance
            && (self.positions.is_empty() || self.positions.contains(&position))
    }

    #[must_use]
    pub fn total_weight(&self) -> u16 {
        self.outcomes
            .iter()
            .map(|outcome| u16::from(outcome.weight))
            .sum()
    }

    /// The outcome of a draw `1..=total_weight`.
    #[must_use]
    pub fn outcome(&self, mut draw: u16) -> Option<&StepOutcome> {
        self.outcomes.iter().find(|outcome| {
            let weight = u16::from(outcome.weight);
            let hit = draw <= weight;
            draw = draw.saturating_sub(weight);
            hit
        })
    }

    pub(super) fn check(&self) -> Result<(), String> {
        let distinct = self.positions.iter().collect::<BTreeSet<_>>().len();
        let valid = self
            .key
            .strip_prefix("oteryn:creature-step/")
            .is_some_and(|name| !name.is_empty())
            && super::valid_quest_key(&self.key)
            && self
                .creature
                .strip_prefix("oteryn:creature.")
                .is_some_and(|name| !name.is_empty())
            && self.appearance != 0
            && self.positions.len() <= MAX_POSITIONS
            && distinct == self.positions.len()
            && self.positions.iter().all(on_map)
            && (1..=MAX_OUTCOMES).contains(&self.outcomes.len())
            && self.outcomes.iter().all(StepOutcome::valid)
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid creature step {}", self.key))
    }
}

/// Every `interval_ms` each of these tiles changes between both appearances. A tile that shows
/// neither gets the first one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimedToggle {
    pub key: String,
    pub first: u16,
    pub second: u16,
    pub interval_ms: u32,
    pub positions: Vec<Position>,
    pub sources: Vec<String>,
}

impl TimedToggle {
    /// The appearance after `shown`, the one of the two that the tile shows now.
    #[must_use]
    pub const fn next(&self, shown: u16) -> Option<u16> {
        if shown == self.first {
            Some(self.second)
        } else if shown == self.second {
            Some(self.first)
        } else {
            None
        }
    }

    pub(super) fn check(&self) -> Result<(), String> {
        let distinct = self.positions.iter().collect::<BTreeSet<_>>().len();
        let valid = self
            .key
            .strip_prefix("oteryn:timed-toggle/")
            .is_some_and(|name| !name.is_empty())
            && super::valid_quest_key(&self.key)
            && self.first != 0
            && self.second != 0
            && self.first != self.second
            && (1_000..=MAX_RESET_MS).contains(&self.interval_ms)
            && (1..=MAX_POSITIONS).contains(&self.positions.len())
            && distinct == self.positions.len()
            && self.positions.iter().all(on_map)
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid timed toggle {}", self.key))
    }
}

#[must_use]
pub fn rows() -> &'static [CreatureStep] {
    &mechanic_tables::get().creature_steps
}

#[must_use]
pub fn toggles() -> &'static [TimedToggle] {
    &mechanic_tables::get().timed_toggles
}

/// The appearances that rows of the mechanic tables put on the map. The map facts must know each
/// one, also when no tile of the base map shows it.
#[must_use]
pub fn shown_later() -> BTreeSet<u16> {
    let table = mechanic_tables::get();
    let steps = table
        .creature_steps
        .iter()
        .flat_map(|row| &row.outcomes)
        .filter_map(|outcome| outcome.becomes.map(|becomes| becomes.appearance));
    let toggles = table
        .timed_toggles
        .iter()
        .flat_map(|row| [row.first, row.second]);
    let left = table
        .step_hazards
        .iter()
        .filter_map(|row| row.leaves.as_ref().map(|leaves| leaves.appearance));
    let offered = table
        .ground_adds
        .iter()
        .filter_map(|row| row.offering.as_ref())
        .flat_map(|offering| [offering.taken, offering.placed]);
    let scripted = table.quest_scripts.iter().flat_map(|row| row.shows());
    steps
        .chain(toggles)
        .chain(left)
        .chain(offered)
        .chain(scripted)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn step() -> Value {
        // Crystal movements_task_truffles.lua:12-20.
        json!({
            "key": "oteryn:creature-step/bigfoot/truffles",
            "creature": "oteryn:creature.mushroom_sniffer",
            "appearance": 15829, "except_action": 100,
            "outcomes": [
                {"weight": 2, "effect": 3, "becomes":
                    {"appearance": 15701, "minimum_ms": 40000, "maximum_ms": 40000}},
                {"weight": 1, "effect": 35, "becomes":
                    {"appearance": 15830, "minimum_ms": 12000, "maximum_ms": 12000}}
            ],
            "sources": ["fixture"]
        })
    }

    fn read(value: Value) -> Result<CreatureStep, String> {
        let row: CreatureStep = serde_json::from_value(value).map_err(|error| error.to_string())?;
        row.check().map(|()| row)
    }

    #[test]
    fn the_sniffer_digs_a_truffle_once_in_three() -> Result<(), String> {
        let row = read(step())?;
        assert_eq!(row.total_weight(), 3);
        let shown = |draw| {
            row.outcome(draw)
                .and_then(|outcome| outcome.becomes)
                .map(|becomes| becomes.appearance)
        };
        assert_eq!(
            [shown(1), shown(2), shown(3), shown(4)],
            [Some(15701), Some(15701), Some(15830), None]
        );
        let at = Position {
            x: 1,
            y: 1,
            floor: -9,
        };
        assert!(row.reacts(at, 15829));
        assert!(!row.reacts(at, 15830));
        Ok(())
    }

    #[test]
    fn a_wrong_creature_step_is_refused() {
        for (field, value) in [
            ("key", json!("oteryn:step-hazard/x")),
            ("creature", json!("mushroom sniffer")),
            ("appearance", json!(0)),
            ("outcomes", json!([])),
            ("outcomes", json!([{"weight": 0}])),
            ("outcomes", json!([{"weight": 1, "radius": 6}])),
            ("positions", json!([{"x": 1, "y": 1, "floor": 7}])),
            ("sources", json!([])),
            ("unknown", json!(1)),
        ] {
            let mut wrong = step();
            wrong[field] = value;
            assert!(read(wrong).is_err(), "{field}");
        }
    }

    /// Crystal globalevents_crate.lua:31-37.
    #[test]
    fn a_toggle_changes_between_its_two_objects() -> Result<(), String> {
        let row: TimedToggle = serde_json::from_value(json!({
            "key": "oteryn:timed-toggle/wrath/trapdoors", "first": 11257, "second": 11258,
            "interval_ms": 10000, "positions": [{"x": 33385, "y": 31139, "floor": -8}],
            "sources": ["fixture"]
        }))
        .map_err(|error| error.to_string())?;
        row.check()?;
        assert_eq!(row.next(11257), Some(11258));
        assert_eq!(row.next(11258), Some(11257));
        assert_eq!(row.next(1), None);
        Ok(())
    }
}
