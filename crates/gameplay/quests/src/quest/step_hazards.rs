//! Tiles and grounds that hurt the player who steps on them: the `step_hazard` rows of
//! `content/quests/mechanic-tables`. No row of this kind is needed.
use super::mechanic_tables;
use super::world_callbacks::{Harm, Position};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const MAX_POSITIONS: usize = 512;
const MAX_LEFT_POSITIONS: usize = 32;

/// The hit for players of one base vocation, in place of the common one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VocationHarm {
    pub vocation: String,
    pub harm: Harm,
}

/// A poison that starts with `initial` and falls by one point, drawn as the donor draws it.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepPoison {
    pub minimum: u32,
    pub maximum: u32,
    pub initial: u32,
    pub interval_ms: u32,
    /// The magic effect on the poisoned player.
    #[serde(default)]
    pub effect: Option<u16>,
}

/// The look that the player has for a while after the step.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepOutfit {
    pub look_type: u16,
    pub duration_ms: u32,
    /// The magic effect on the player.
    #[serde(default)]
    pub effect: Option<u16>,
}

/// The trap works only while this tile holds exactly so many things: its ground, the objects on
/// it and the creatures there.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepArming {
    pub position: Position,
    pub things: u8,
}

/// Objects that the sprung trap leaves on these tiles.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepLeaves {
    pub appearance: u16,
    pub positions: Vec<Position>,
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
    /// A hazard has a hit, a poison, a look or several of them.
    #[serde(default)]
    pub harm: Option<Harm>,
    #[serde(default)]
    pub vocation: Option<VocationHarm>,
    #[serde(default)]
    pub poison: Option<StepPoison>,
    #[serde(default)]
    pub outfit: Option<StepOutfit>,
    #[serde(default)]
    pub armed_by: Option<StepArming>,
    #[serde(default)]
    pub leaves: Option<StepLeaves>,
    /// One step in this many hurts.
    #[serde(default = "always")]
    pub one_in: u8,
    pub sources: Vec<String>,
}

const fn always() -> u8 {
    1
}

pub(super) fn on_map(at: &Position) -> bool {
    at.x != 0 && at.y != 0 && (-15..=0).contains(&at.floor)
}

impl StepPoison {
    fn valid(&self) -> bool {
        self.minimum != 0
            && self.minimum <= self.maximum
            && self.maximum <= 2_500
            && (1..=self.maximum.min(128)).contains(&self.initial)
            && (1_000..=60_000).contains(&self.interval_ms)
            && self.effect.is_none_or(|effect| (1..=255).contains(&effect))
    }
}

impl StepOutfit {
    fn valid(&self) -> bool {
        self.look_type != 0
            && (1_000..=3_600_000).contains(&self.duration_ms)
            && self.effect.is_none_or(|effect| (1..=255).contains(&effect))
    }
}

impl StepHazard {
    #[must_use]
    pub fn harm_for(&self, base_vocation: Option<&str>) -> Option<&Harm> {
        self.vocation
            .as_ref()
            .filter(|own| base_vocation == Some(own.vocation.as_str()))
            .map(|own| &own.harm)
            .or(self.harm.as_ref())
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
            && self.positions.iter().all(on_map)
            && (self.harm.is_some() || self.poison.is_some() || self.outfit.is_some())
            && self.harm.is_none_or(|harm| harm.valid())
            && self.poison.is_none_or(|poison| poison.valid())
            && self.outfit.is_none_or(|outfit| outfit.valid())
            && self
                .armed_by
                .is_none_or(|arming| on_map(&arming.position) && arming.things != 0)
            && self.leaves.as_ref().is_none_or(|leaves| {
                leaves.appearance != 0
                    && !leaves.positions.is_empty()
                    && leaves.positions.len() <= MAX_LEFT_POSITIONS
                    && leaves.positions.iter().all(on_map)
            })
            && self.vocation.as_ref().is_none_or(|own| {
                self.harm.is_some()
                    && own.harm.valid()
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
        let maximum = |vocation| hit[0].harm_for(vocation).map(|harm| harm.maximum);
        assert_eq!(maximum(Some("sorcerer")), Some(300));
        assert_eq!(maximum(Some("knight")), Some(1200));
        assert_eq!(maximum(None), Some(1200));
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
            ("harm", json!(null)),
            (
                "poison",
                json!({"minimum": 20, "maximum": 70, "initial": 71, "interval_ms": 6000}),
            ),
            ("outfit", json!({"look_type": 0, "duration_ms": 30_000})),
            ("outfit", json!({"look_type": 1065, "duration_ms": 0})),
            (
                "armed_by",
                json!({"position": {"x": 1, "y": 1, "floor": 0}, "things": 0}),
            ),
            ("leaves", json!({"appearance": 2121, "positions": []})),
            ("unknown", json!(1)),
        ] {
            let mut wrong = base.clone();
            wrong[field] = value;
            assert!(row(wrong).is_err(), "{field}");
        }
    }

    /// Crystal movements_enter_thalas_poison_tile.lua:1-7 only poisons; trap_in_the_tree.lua:14-18
    /// hits while its tile holds two things and leaves a poison field on seven tiles.
    #[test]
    fn a_hazard_can_poison_alone_and_a_trap_can_be_armed() -> Result<(), String> {
        let poison = row(json!({
            "key": "oteryn:step-hazard/ancient-tombs/thalas",
            "positions": [{"x": 33362, "y": 32811, "floor": -14}],
            "poison": {"minimum": 20, "maximum": 70, "initial": 50, "interval_ms": 6000, "effect": 9},
            "sources": ["fixture"]
        }))?;
        assert!(poison.harm_for(Some("knight")).is_none());
        assert_eq!(poison.poison.map(|poison| poison.initial), Some(50));
        // Crystal movements_mazzinor.lua:1-3 only changes the look.
        row(json!({
            "key": "oteryn:step-hazard/secret-library/vortex", "appearance": 28673,
            "positions": [{"x": 32717, "y": 32716, "floor": -10}],
            "outfit": {"look_type": 1065, "duration_ms": 30_000, "effect": 12},
            "sources": ["fixture"]
        }))?;
        let trap = row(json!({
            "key": "oteryn:step-hazard/paradox-tower/tree",
            "positions": [{"x": 32497, "y": 31888, "floor": -7}],
            "harm": {"element": "earth", "minimum": 200, "maximum": 200},
            "armed_by": {"position": {"x": 32502, "y": 31890, "floor": -7}, "things": 2},
            "leaves": {"appearance": 2121, "positions": [{"x": 32502, "y": 31890, "floor": -7}]},
            "sources": ["fixture"]
        }))?;
        assert_eq!(trap.armed_by.map(|arming| arming.things), Some(2));
        assert_eq!(trap.leaves.map(|leaves| leaves.positions.len()), Some(1));
        Ok(())
    }
}
