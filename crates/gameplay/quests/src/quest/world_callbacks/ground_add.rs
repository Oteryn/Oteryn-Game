//! Ground AddItem callbacks whose player is selected independently of the mover.
use super::Position;
use crate::quest::{mechanic_tables, step_hazards::on_map};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

pub const TRANSITION_PREFIX: &str = "oteryn:quest-transition/ground-add/";

const MAX_ITEMS: usize = 256;
const MAX_AREA_CELLS: usize = 128;
const MAX_SHOWN_MS: u32 = 3_600_000;

/// A bound on a track after the progress entries before it applied.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reached {
    pub track: String,
    pub at_least: i64,
}

impl Reached {
    fn holds(&self, values: &BTreeMap<&str, i64>) -> bool {
        values
            .get(self.track.as_str())
            .is_some_and(|value| *value >= self.at_least)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub track: String,
    /// The new value, or with `add` the number to add.
    pub value: i64,
    pub at_most: Option<i64>,
    #[serde(default)]
    pub add: bool,
    #[serde(default)]
    pub when: Option<Reached>,
}

impl Progress {
    pub fn successor(&self, current: i64) -> i64 {
        if self.at_most.is_some_and(|maximum| current > maximum) {
            current
        } else if self.add {
            current.saturating_add(self.value)
        } else {
            self.value
        }
    }
}

/// Every tile between both corners.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub from: Position,
    pub to: Position,
}

impl Area {
    fn cells(self) -> impl Iterator<Item = Position> {
        (self.from.x..=self.to.x).flat_map(move |x| {
            (self.from.y..=self.to.y).map(move |y| Position {
                x,
                y,
                floor: self.from.floor,
            })
        })
    }
}

/// An offering place that takes one item, shows it and is free again after `for_ms`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offering {
    /// The place takes nothing while this tile does not show `ready`.
    pub sign: Position,
    pub ready: u16,
    pub taken: u16,
    /// Shown on the anchor in place of the item.
    pub placed: u16,
    pub for_ms: u32,
}

/// The line that the recipient gets when the bound holds.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    pub text: String,
    pub when: Reached,
}

/// A basin has one `recipient` tile and a `destination`. An offering has `areas` instead, and
/// nobody is teleported.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundAdd {
    pub key: String,
    pub quest: String,
    pub anchor: Position,
    pub ordinal: u8,
    pub appearance: u16,
    /// The complete arriving stack is consumed, including a split from a larger stack.
    pub item: String,
    /// More items that the place takes.
    #[serde(default)]
    pub items: Vec<String>,
    /// Only the top creature on this tile can receive the journal and teleport.
    #[serde(default)]
    pub recipient: Option<Position>,
    /// The first tile, by x and then y, whose top creature is a player gives the recipient.
    #[serde(default)]
    pub areas: Vec<Area>,
    #[serde(default)]
    pub destination: Option<Position>,
    pub progress: Vec<Progress>,
    #[serde(default)]
    pub offering: Option<Offering>,
    #[serde(default)]
    pub notice: Option<Notice>,
    pub burn_effect: u16,
    pub mismatch_effect: u16,
    pub arrival_effect: u16,
    #[serde(default)]
    pub sources: Vec<String>,
}

impl GroundAdd {
    /// Every item that the place takes.
    pub fn accepted(&self) -> Vec<&str> {
        std::iter::once(&self.item)
            .chain(&self.items)
            .map(String::as_str)
            .collect()
    }

    /// The tiles that can give the recipient, in the order of the search.
    pub fn recipients(&self) -> impl Iterator<Item = Position> {
        self.recipient
            .into_iter()
            .chain(self.areas.iter().flat_map(|area| area.cells()))
    }

    /// The tracks that this rule reads or writes.
    pub fn tracks(&self) -> BTreeSet<&str> {
        self.progress
            .iter()
            .flat_map(|step| {
                std::iter::once(&step.track).chain(step.when.as_ref().map(|when| &when.track))
            })
            .chain(self.notice.as_ref().map(|notice| &notice.when.track))
            .map(String::as_str)
            .collect()
    }

    /// Applies the entries in order. The answer says whether the notice is due.
    pub fn apply(&self, values: &mut BTreeMap<&str, i64>) -> bool {
        for step in &self.progress {
            if step.when.as_ref().is_none_or(|when| when.holds(values))
                && let Some(value) = values.get_mut(step.track.as_str())
            {
                *value = step.successor(*value);
            }
        }
        self.notice
            .as_ref()
            .is_some_and(|notice| notice.when.holds(values))
    }

    /// A row of the mechanic tables. The basins keep their own file.
    pub(in crate::quest) fn check(&self) -> Result<(), String> {
        let area = |area: &Area| {
            on_map(&area.from)
                && on_map(&area.to)
                && area.from.floor == area.to.floor
                && area.from.x <= area.to.x
                && area.from.y <= area.to.y
                && usize::from(area.to.x - area.from.x + 1)
                    * usize::from(area.to.y - area.from.y + 1)
                    <= MAX_AREA_CELLS
        };
        let offering = |offering: &Offering| {
            on_map(&offering.sign)
                && offering.sign != self.anchor
                && offering.ready != 0
                && offering.taken != 0
                && offering.ready != offering.taken
                && offering.placed != 0
                && (1_000..=MAX_SHOWN_MS).contains(&offering.for_ms)
        };
        let item =
            |key: &str| key.starts_with("oteryn:item.") && crate::quest::valid_quest_key(key);
        let accepted = self.accepted();
        let valid = self
            .key
            .strip_prefix(TRANSITION_PREFIX)
            .is_some_and(|name| !name.is_empty())
            && crate::quest::valid_quest_key(&self.key)
            && on_map(&self.anchor)
            && self.appearance != 0
            && accepted.len() <= MAX_ITEMS
            && accepted.iter().copied().all(item)
            && accepted.iter().collect::<BTreeSet<_>>().len() == accepted.len()
            && self.recipient.is_none()
            && self.destination.is_none()
            && !self.areas.is_empty()
            && self.areas.len() <= 8
            && self.areas.iter().all(area)
            && !self.progress.is_empty()
            && self.progress.iter().all(|step| {
                step.value >= 0 && (!step.add || (step.value > 0 && step.at_most.is_some()))
            })
            && self.offering.as_ref().is_some_and(offering)
            && self
                .notice
                .as_ref()
                .is_none_or(|notice| !notice.text.is_empty() && notice.text.len() <= 255)
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid ground offering {}", self.key))
    }
}

pub fn rules() -> Result<&'static [GroundAdd], &'static serde_json::Error> {
    static RULES: OnceLock<Result<Vec<GroundAdd>, serde_json::Error>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../../../content/quests/world-callbacks/ancient-tomb-basins.json"
            ))
        })
        .as_deref()
}

/// The basins and the offerings of the mechanic tables.
fn all() -> impl Iterator<Item = &'static GroundAdd> {
    rules()
        .unwrap_or_default()
        .iter()
        .chain(&mechanic_tables::get().ground_adds)
}

pub fn at(position: Position) -> Option<&'static GroundAdd> {
    all().find(|rule| rule.anchor == position)
}

pub fn by_key(key: &str) -> Option<&'static GroundAdd> {
    all().find(|rule| rule.key == key)
}

/// Whether a basin moves the player who stands on this tile.
pub fn moves_from(position: Position) -> bool {
    rules().is_ok_and(|rules| rules.iter().any(|rule| rule.recipient == Some(position)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ancient_tomb_ground_add_companion_wall_uses_existing_scene_evacuation()
    -> Result<(), Box<dyn std::error::Error>> {
        let callbacks = super::super::load()?;
        let walls: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.key.contains("/ancient-tombs-morguthis-wall-"))
            .collect();
        assert_eq!(walls.len(), 2);
        assert_ne!(walls[0].selector.native, walls[1].selector.native);
        assert_eq!(walls[0].effects.scene, walls[1].effects.scene);
        for wall in walls {
            let scene = wall.effects.scene.as_ref().ok_or("Morguthis wall scene")?;
            assert!(wall.reversible);
            assert!(wall.selector.native.is_some());
            assert!(scene.toggle_by_presence);
            assert!(scene.relocate_items_close);
            assert_eq!(scene.open[0].remove, scene.close[0].create);
            assert_eq!(scene.close[0].position, scene.evacuate_close[0].from);
            assert!(scene.evacuate_close[0].all);
        }
        Ok(())
    }

    #[test]
    fn ancient_tomb_ground_add_rules_use_distinct_retained_anchors_and_real_tracks()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let rules = rules()?;
        assert_eq!(rules.len(), 8);
        for rule in rules {
            assert_eq!(at(rule.anchor).map(|matched| &matched.key), Some(&rule.key));
            let recipient = rule.recipient.ok_or("recipient tile")?;
            assert_eq!(rule.recipients().collect::<Vec<_>>(), [recipient]);
            assert_eq!(rule.anchor.floor, recipient.floor);
            assert_eq!(
                rule.anchor.x.abs_diff(recipient.x) + rule.anchor.y.abs_diff(recipient.y),
                1
            );
            assert!(rule.destination.is_some_and(|to| to != recipient));
            assert!(moves_from(recipient));
            assert!(rule.key.starts_with(TRANSITION_PREFIX));
            for progress in &rule.progress {
                let track = catalogue
                    .catalogue()
                    .track(&progress.track)
                    .ok_or("missing basin track")?;
                assert_eq!(track.quest, rule.quest);
                assert_eq!(progress.successor(track.initial), progress.value);
                if let Some(maximum) = progress.at_most {
                    assert_eq!(progress.successor(maximum + 2), maximum + 2);
                }
            }
        }
        Ok(())
    }

    fn pillar() -> serde_json::Value {
        // Crystal movements_sacrifice_foods.lua:126-131, 164-206.
        serde_json::json!({
            "key": "oteryn:quest-transition/ground-add/darashia-pillar-1",
            "quest": "oteryn:quest.the_secret_library_quest",
            "anchor": {"x": 32963, "y": 32280, "floor": -10}, "ordinal": 1, "appearance": 15487,
            "item": "oteryn:item.tibia.i3606", "items": ["oteryn:item.tibia.i3250"],
            "areas": [
                {"from": {"x": 32964, "y": 32278, "floor": -10},
                 "to": {"x": 32966, "y": 32290, "floor": -10}},
                {"from": {"x": 32961, "y": 32288, "floor": -10},
                 "to": {"x": 32963, "y": 32290, "floor": -10}}
            ],
            "progress": [
                {"track": "eaten", "value": 1, "at_most": 3, "add": true},
                {"track": "line", "value": 6, "at_most": 5,
                 "when": {"track": "eaten", "at_least": 4}}
            ],
            "offering": {"sign": {"x": 32961, "y": 32280, "floor": -10}, "ready": 27987,
                "taken": 27989, "placed": 24490, "for_ms": 300000},
            "notice": {"text": "You have completed the food offering ritual!",
                "when": {"track": "eaten", "at_least": 4}},
            "burn_effect": 0, "mismatch_effect": 0, "arrival_effect": 0,
            "sources": ["fixture"]
        })
    }

    fn read(value: serde_json::Value) -> Result<GroundAdd, String> {
        let rule: GroundAdd = serde_json::from_value(value).map_err(|error| error.to_string())?;
        rule.check().map(|()| rule)
    }

    #[test]
    fn the_fourth_offering_ends_the_ritual_and_lowers_nothing() -> Result<(), String> {
        let rule = read(pillar())?;
        assert_eq!(rule.tracks(), BTreeSet::from(["eaten", "line"]));
        let mut values = BTreeMap::from([("eaten", 0), ("line", 2)]);
        for (due, after) in [
            (false, [1, 2]),
            (false, [2, 2]),
            (false, [3, 2]),
            (true, [4, 6]),
        ] {
            assert_eq!(rule.apply(&mut values), due);
            assert_eq!([values["eaten"], values["line"]], after);
        }
        values.insert("line", 7);
        assert!(rule.apply(&mut values), "the line shows again");
        assert_eq!([values["eaten"], values["line"]], [4, 7]);
        Ok(())
    }

    #[test]
    fn the_first_area_is_searched_by_column_and_then_the_second() -> Result<(), String> {
        let rule = read(pillar())?;
        let cells: Vec<_> = rule.recipients().map(|cell| (cell.x, cell.y)).collect();
        assert_eq!(cells.len(), 39 + 9);
        assert_eq!(cells[..2], [(32964, 32278), (32964, 32279)]);
        assert_eq!(cells[13], (32965, 32278));
        assert_eq!(cells[39], (32961, 32288));
        assert_eq!(
            rule.accepted(),
            ["oteryn:item.tibia.i3606", "oteryn:item.tibia.i3250"]
        );
        Ok(())
    }

    #[test]
    fn a_wrong_offering_is_refused() {
        for (field, value) in [
            ("key", serde_json::json!("oteryn:quest-transition/x")),
            ("items", serde_json::json!(["oteryn:item.tibia.i3606"])),
            ("areas", serde_json::json!([])),
            (
                "destination",
                serde_json::json!({"x": 1, "y": 1, "floor": -7}),
            ),
            (
                "progress",
                serde_json::json!([{"track": "eaten", "value": 1, "add": true}]),
            ),
            ("offering", serde_json::json!(null)),
            ("sources", serde_json::json!([])),
        ] {
            let mut wrong = pillar();
            wrong[field] = value;
            assert!(read(wrong).is_err(), "{field}");
        }
    }
}
