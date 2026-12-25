//! Tiles and grounds that hurt the player who steps on them: the `step_hazard` rows of
//! `content/quests/mechanic-tables`. No row of this kind is needed.
use super::mechanic_tables;
use super::world_callbacks::{Harm, Position};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const MAX_POSITIONS: usize = 512;

/// The hit for players of one base vocation, in place of the common one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VocationHarm {
    pub vocation: String,
    pub harm: Harm,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepHazard {
    pub key: String,
    /// The tile must show this object or ground. Without `positions` it hurts everywhere.
    #[serde(default)]
    pub appearance: Option<u16>,
    #[serde(default)]
    pub positions: Vec<Position>,
    pub harm: Harm,
    #[serde(default)]
    pub vocation: Option<VocationHarm>,
    /// One step in this many hurts.
    #[serde(default = "always")]
    pub one_in: u8,
    pub sources: Vec<String>,
}

const fn always() -> u8 {
    1
}

impl StepHazard {
    #[must_use]
    pub fn harm_for(&self, base_vocation: Option<&str>) -> &Harm {
        self.vocation
            .as_ref()
            .filter(|own| base_vocation == Some(own.vocation.as_str()))
            .map_or(&self.harm, |own| &own.harm)
    }

    pub(super) fn check(&self) -> Result<(), String> {
        let distinct = self.positions.iter().collect::<BTreeSet<_>>().len();
        let valid = self
            .key
            .strip_prefix("oteryn:step-hazard/")
            .is_some_and(|name| !name.is_empty())
            && super::valid_quest_key(&self.key)
            && self.appearance != Some(0)
            && (self.appearance.is_some() || !self.positions.is_empty())
            && self.positions.len() <= MAX_POSITIONS
            && distinct == self.positions.len()
            && self
                .positions
                .iter()
                .all(|at| at.x != 0 && at.y != 0 && (-15..=0).contains(&at.floor))
            && self.harm.valid()
            && self.vocation.as_ref().is_none_or(|own| {
                own.harm.valid()
                    && matches!(
                        own.vocation.as_str(),
                        "druid" | "sorcerer" | "paladin" | "knight" | "monk"
                    )
            })
            && self.one_in != 0
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid step hazard {}", self.key))
    }
}

/// Rows by tile, and rows by ground for the ones without a position.
pub(super) struct Index<'a> {
    tiles: BTreeMap<Position, Vec<&'a StepHazard>>,
    grounds: BTreeMap<u16, Vec<&'a StepHazard>>,
}

impl<'a> Index<'a> {
    pub(super) fn new(rows: &'a [StepHazard]) -> Self {
        let mut index = Self {
            tiles: BTreeMap::new(),
            grounds: BTreeMap::new(),
        };
        for row in rows {
            for at in &row.positions {
                index.tiles.entry(*at).or_default().push(row);
            }
            if let Some(appearance) = row.appearance.filter(|_| row.positions.is_empty()) {
                index.grounds.entry(appearance).or_default().push(row);
            }
        }
        index
    }

    pub(super) fn at(&self, position: Position, shown: &[u16]) -> Vec<&'a StepHazard> {
        let tile = self
            .tiles
            .get(&position)
            .into_iter()
            .flatten()
            .filter(|row| {
                row.appearance
                    .is_none_or(|appearance| shown.contains(&appearance))
            });
        let grounds = self
            .grounds
            .iter()
            .filter(|(appearance, _)| shown.contains(appearance))
            .flat_map(|(_, rows)| rows);
        tile.chain(grounds).copied().collect()
    }
}

/// The hazards of one entered tile that shows these appearances.
#[must_use]
pub fn at(position: Position, shown: &[u16]) -> Vec<&'static StepHazard> {
    static INDEX: OnceLock<Index<'static>> = OnceLock::new();
    INDEX
        .get_or_init(|| Index::new(&mechanic_tables::get().step_hazards))
        .at(position, shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn row(value: Value) -> Result<StepHazard, String> {
        let row: StepHazard = serde_json::from_value(value).map_err(|error| error.to_string())?;
        row.check().map(|()| row)
    }

    /// Crystal movements_fire_tile.lua:3,48-56: aid 2042 costs a sorcerer 300 fire and the
    /// others 1200 physical. movements_area_damage.lua:9-11: ground 918 hurts one step in 24.
    #[test]
    fn a_tile_hurts_by_vocation_and_a_ground_everywhere() -> Result<(), String> {
        let rows = [
            row(json!({
                "key": "oteryn:step-hazard/pits-of-inferno/sorcerer-1200",
                "positions": [{"x": 32830, "y": 32345, "floor": -11}],
                "harm": {"element": "physical", "minimum": 1200, "maximum": 1200, "effect": 37},
                "vocation": {"vocation": "sorcerer", "harm":
                    {"element": "fire", "minimum": 300, "maximum": 300, "effect": 16}},
                "sources": ["fixture"]
            }))?,
            row(json!({
                "key": "oteryn:step-hazard/demon-oak/roots", "appearance": 918, "one_in": 24,
                "harm": {"element": "earth", "minimum": 270, "maximum": 310, "effect": 51},
                "sources": ["fixture"]
            }))?,
        ];
        let index = Index::new(&rows);
        let tile = Position {
            x: 32830,
            y: 32345,
            floor: -11,
        };
        let hit = index.at(tile, &[1]);
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].harm_for(Some("sorcerer")).maximum, 300);
        assert_eq!(hit[0].harm_for(Some("knight")).maximum, 1200);
        assert_eq!(hit[0].harm_for(None).maximum, 1200);
        let beside = Position { x: 32831, ..tile };
        assert!(index.at(beside, &[1]).is_empty());
        let roots = index.at(beside, &[918]);
        assert_eq!((roots.len(), roots[0].one_in), (1, 24));
        Ok(())
    }

    #[test]
    fn a_wrong_hazard_is_refused() {
        let base = json!({
            "key": "oteryn:step-hazard/t18", "appearance": 22675,
            "harm": {"element": "fire", "minimum": 500, "maximum": 500}, "sources": ["fixture"]
        });
        assert!(row(base.clone()).is_ok());
        for (field, value) in [
            ("key", json!("oteryn:quest/t18")),
            ("appearance", json!(null)),
            ("one_in", json!(0)),
            ("sources", json!([])),
            ("positions", json!([{"x": 1, "y": 1, "floor": 7}])),
            (
                "harm",
                json!({"element": "fire", "minimum": 2, "maximum": 1}),
            ),
            ("unknown", json!(1)),
        ] {
            let mut wrong = base.clone();
            wrong[field] = value;
            assert!(row(wrong).is_err(), "{field}");
        }
    }
}
