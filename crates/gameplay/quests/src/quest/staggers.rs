//! Tiles that throw the player about by chance: the `stagger` rows of
//! `content/quests/mechanic-tables`. No row of this kind is needed.
use super::mechanic_tables;
use super::step_hazards::on_map;
use super::world_callbacks::Position;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const MAX_POSITIONS: usize = 512;

/// One step on `positions` draws a number in `1..=of`. A number without an outcome lets the
/// player walk on.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stagger {
    pub key: String,
    pub positions: Vec<Position>,
    pub of: u16,
    pub outcomes: Vec<Outcome>,
    pub sources: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub draw: u16,
    /// Where the player lands, counted from the tile. Without it, on the tile he came from.
    #[serde(default)]
    pub shift: Option<Shift>,
    #[serde(default)]
    pub gasp: Option<Gasp>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shift {
    #[serde(default)]
    pub x: i16,
    #[serde(default)]
    pub y: i16,
}

/// Once in so many of these falls. The effect shows on the tile that the player came from.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gasp {
    pub one_in: u16,
    pub message: String,
    pub effect: u16,
}

impl Stagger {
    #[must_use]
    pub fn outcome(&self, draw: u16) -> Option<&Outcome> {
        self.outcomes.iter().find(|outcome| outcome.draw == draw)
    }

    pub(super) fn check(&self) -> Result<(), String> {
        let tiles: BTreeSet<&Position> = self.positions.iter().collect();
        let draws: BTreeSet<u16> = self.outcomes.iter().map(|outcome| outcome.draw).collect();
        let valid = !self.positions.is_empty()
            && self.positions.len() <= MAX_POSITIONS
            && tiles.len() == self.positions.len()
            && self.positions.iter().all(on_map)
            && !self.outcomes.is_empty()
            && draws.len() == self.outcomes.len()
            && self.outcomes.iter().all(|outcome| {
                (1..=self.of).contains(&outcome.draw)
                    && outcome.shift.is_none_or(|shift| {
                        (shift.x, shift.y) != (0, 0)
                            && shift.x.unsigned_abs() <= 8
                            && shift.y.unsigned_abs() <= 8
                    })
                    && outcome.gasp.as_ref().is_none_or(|gasp| {
                        gasp.one_in != 0
                            && (1..=255).contains(&gasp.effect)
                            && !gasp.message.trim().is_empty()
                            && gasp.message.len() <= 255
                    })
            })
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid stagger {}", self.key))
    }
}

impl Outcome {
    /// Where the player lands who stepped from `origin` on `tile`.
    #[must_use]
    pub fn landing(&self, tile: Position, origin: Position) -> Option<Position> {
        let Some(shift) = self.shift else {
            return Some(origin);
        };
        Some(Position {
            x: tile.x.checked_add_signed(shift.x)?,
            y: tile.y.checked_add_signed(shift.y)?,
            floor: tile.floor,
        })
    }
}

fn index_of(rows: &'static [Stagger]) -> BTreeMap<Position, &'static Stagger> {
    rows.iter()
        .flat_map(|row| row.positions.iter().map(move |at| (*at, row)))
        .collect()
}

#[must_use]
pub fn at(position: Position) -> Option<&'static Stagger> {
    static INDEX: OnceLock<BTreeMap<Position, &'static Stagger>> = OnceLock::new();
    INDEX
        .get_or_init(|| index_of(&mechanic_tables::get().staggers))
        .get(&position)
        .copied()
}

#[cfg(test)]
#[path = "staggers_tests.rs"]
mod tests;
