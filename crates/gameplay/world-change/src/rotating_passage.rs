//! Reset-owned bindings for a selected entrance and an independently selected population.
use crate::variants::{distinct_positions, valid_position, valid_spawn};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub type Position = (u16, u16, i8);
pub const SPIRIT_GROUNDS: &str = "spirit_grounds";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    // Recipe order is persisted. New gates and populations append to their arrays.
    gate: u8,
    population: u8,
}

#[derive(Debug, Deserialize)]
pub struct Passage {
    pub key: String,
    pub closed_layer: String,
    pub arrival: Position,
    pub exit: Position,
    pub marker: u16,
    pub requires_premium: bool,
    /// What a player without Premium reads at the entrance.
    #[serde(default = "premium_message")]
    pub premium_message: String,
    pub gates: Vec<Gate>,
    pub populations: Vec<String>,
    pub homes: Vec<Position>,
    pub respawn_ms: u64,
}

fn premium_message() -> String {
    "This entrance requires Premium.".to_owned()
}

#[derive(Debug, Deserialize)]
pub struct Gate {
    pub layer: String,
    pub entry: Position,
    pub return_to: Position,
}

#[derive(Deserialize)]
struct Recipes {
    passages: Vec<Passage>,
}

pub fn passages() -> &'static [Passage] {
    static RECIPES: OnceLock<Vec<Passage>> = OnceLock::new();
    RECIPES.get_or_init(|| {
        decode_passages(include_str!(
            "../../../../content/encounters/world-changes/rotating-passages.json"
        ))
        .unwrap_or_default()
    })
}

fn decode_passages(json: &str) -> Option<Vec<Passage>> {
    let recipes: Recipes = serde_json::from_str(json).ok()?;
    let mut keys = BTreeSet::new();
    let mut layers = BTreeSet::new();
    ((1..=256).contains(&recipes.passages.len())
        && recipes.passages.iter().all(|p| {
            !p.key.is_empty()
                && keys.insert(&p.key)
                && !p.closed_layer.is_empty()
                && layers.insert(&p.closed_layer)
                && p.marker != 0
                && (1..=255).contains(&p.premium_message.len())
                && valid_position(p.arrival)
                && valid_position(p.exit)
                && (1..=256).contains(&p.gates.len())
                && (1..=256).contains(&p.homes.len())
                && (1..=256).contains(&p.populations.len())
                && distinct_positions(p.homes.iter().copied())
                && distinct_positions(p.gates.iter().map(|gate| gate.entry))
                && p.gates.iter().all(|gate| {
                    !gate.layer.is_empty()
                        && layers.insert(&gate.layer)
                        && valid_position(gate.return_to)
                })
                && {
                    let mut population = BTreeSet::new();
                    p.populations
                        .iter()
                        .all(|key| valid_spawn(key, p.respawn_ms) && population.insert(key))
                }
        }))
    .then_some(recipes.passages)
}

pub fn passage(key: &str) -> Option<&'static Passage> {
    passages().iter().find(|p| p.key == key)
}

impl Passage {
    pub fn select(&self, gate_draw: u64, population_draw: u64) -> Option<Selection> {
        fn index(draw: u64, count: usize) -> Option<u8> {
            if !(1..=256).contains(&count) {
                return None;
            }
            u8::try_from((u128::from(draw) * count as u128) >> 64).ok()
        }
        Some(Selection {
            gate: index(gate_draw, self.gates.len())?,
            population: index(population_draw, self.populations.len())?,
        })
    }

    pub fn resolve(&self, selection: Selection) -> Option<(&Gate, &str)> {
        Some((
            self.gates.get(usize::from(selection.gate))?,
            self.populations.get(usize::from(selection.population))?,
        ))
    }

    /// Requires exactly one admitted layer from this recipe. Regional bundles may omit it.
    pub fn active_gate(&self, layers: &[String]) -> Option<&Gate> {
        let mut admitted = self.gates.iter().filter(|g| layers.contains(&g.layer));
        let gate = admitted.next()?;
        admitted.next().is_none().then_some(gate)
    }

    /// A committed pre-rotation day has an escape route without an open entrance.
    pub fn composed_destination(
        &self,
        layers: &[String],
        at: Position,
    ) -> Option<(Position, bool)> {
        let closed = layers.contains(&self.closed_layer);
        match (closed, self.active_gate(layers)) {
            (false, Some(gate)) => self.destination(gate, at),
            (true, None)
                if at == self.exit && !self.gates.iter().any(|g| layers.contains(&g.layer)) =>
            {
                Some((self.gates.first()?.return_to, false))
            }
            _ => None,
        }
    }

    pub fn destination(&self, gate: &Gate, at: Position) -> Option<(Position, bool)> {
        if at == gate.entry {
            Some((self.arrival, true))
        } else if at == self.exit {
            Some((gate.return_to, false))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{daily::DailyWorldChanges, decision::NativeDecision};

    #[test]
    fn rotating_passage_projects_every_independent_pair_from_a_stored_decision()
    -> Result<(), Box<dyn std::error::Error>> {
        let recipe = passage(SPIRIT_GROUNDS).ok_or("Spirit Grounds recipe")?;
        let draw = |index: usize, count: usize| {
            u64::try_from(((index as u128) << 64).div_ceil(count as u128))
        };
        assert_eq!(recipe.gates.len(), 3);
        assert_eq!(recipe.populations.len(), 4);
        let closed = vec![recipe.closed_layer.clone()];
        for gate in &recipe.gates {
            assert_eq!(recipe.composed_destination(&closed, gate.entry), None);
        }
        assert_eq!(
            recipe.composed_destination(&closed, recipe.exit),
            Some((recipe.gates[0].return_to, false))
        );
        for (g, gate) in recipe.gates.iter().enumerate() {
            for (p, creature) in recipe.populations.iter().enumerate() {
                let gate_draw = draw(g, recipe.gates.len())?;
                let population_draw = draw(p, recipe.populations.len())?;
                let day = DailyWorldChanges::roll(90, 6, 13, |purpose| match purpose {
                    "spirit-grounds-gate" => gate_draw,
                    "spirit-grounds-population" => population_draw,
                    _ => 0,
                });
                let bytes = serde_json::to_vec(&NativeDecision::capture(&day))?;
                let saved: NativeDecision = serde_json::from_slice(&bytes)?;
                let restored = saved.restore().map_err(|e| format!("{e:?}"))?;
                let (_, chosen, population) = restored
                    .spirit_grounds_binding()
                    .ok_or("restored passage")?;
                assert_eq!(chosen.layer, gate.layer);
                assert_eq!(population, creature);
                for candidate in &recipe.populations {
                    assert_eq!(
                        crate::owner::is_active(
                            &restored,
                            &format!(
                                "{SPIRIT_GROUNDS}_population_{}",
                                candidate.trim_start_matches("oteryn:creature.")
                            )
                        ),
                        candidate == creature
                    );
                }

                let layers = restored
                    .layers()
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                let admitted = recipe.active_gate(&layers).ok_or("active gate")?;
                assert_eq!(
                    recipe.destination(admitted, recipe.exit),
                    Some((gate.return_to, false))
                );
                for other in &recipe.gates {
                    assert_eq!(
                        recipe.destination(admitted, other.entry),
                        (other.layer == gate.layer).then_some((recipe.arrival, true))
                    );
                }
                let all = recipe
                    .gates
                    .iter()
                    .map(|g| g.layer.clone())
                    .collect::<Vec<_>>();
                assert!(recipe.active_gate(&all).is_none());
                assert!(recipe.active_gate(&[]).is_none());
            }
        }
        Ok(())
    }

    #[test]
    fn a_passage_may_name_its_own_premium_refusal() -> Result<(), Box<dyn std::error::Error>> {
        let mut source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../content/encounters/world-changes/rotating-passages.json"
        ))?;
        let row = source["passages"][0]
            .as_object_mut()
            .ok_or("first passage")?;
        row.remove("premium_message");
        let read = |source: &serde_json::Value| {
            decode_passages(&source.to_string()).map(|rows| rows[0].premium_message.clone())
        };
        assert_eq!(read(&source), Some(premium_message()));
        source["passages"][0]["premium_message"] = "Only Premium players may pass.".into();
        assert_eq!(
            read(&source).as_deref(),
            Some("Only Premium players may pass.")
        );
        for refused in [String::new(), "a".repeat(256)] {
            source["passages"][0]["premium_message"] = refused.into();
            assert_eq!(read(&source), None);
        }
        Ok(())
    }

    #[test]
    fn rotating_passage_layer_markers_match_entries_and_the_safe_exit()
    -> Result<(), Box<dyn std::error::Error>> {
        let recipe = passage(SPIRIT_GROUNDS).ok_or("Spirit Grounds recipe")?;
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../content/encounters/world-changes/layers.json"
        ))?;
        let layers = source["layers"].as_array().ok_or("compiled layer source")?;
        let choices = std::iter::once((&recipe.closed_layer, None)).chain(
            recipe
                .gates
                .iter()
                .map(|gate| (&gate.layer, Some(gate.entry))),
        );
        for (key, entry) in choices {
            let layer = layers
                .iter()
                .find(|layer| layer["key"] == *key)
                .ok_or("recipe layer")?;
            let tiles = layer["tiles"].as_array().ok_or("layer tiles")?;
            let markers = tiles
                .iter()
                .filter(|tile| {
                    tile["entries"]
                        .as_array()
                        .is_some_and(|entries| entries.iter().any(|item| item[0] == recipe.marker))
                })
                .map(|tile| serde_json::from_value::<Position>(tile["position"].clone()))
                .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
            assert_eq!(
                markers,
                [Some(recipe.exit), entry].into_iter().flatten().collect()
            );
        }
        Ok(())
    }

    #[test]
    fn rotating_passage_legacy_and_zero_epoch_do_not_open_entrances()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(
            DailyWorldChanges::roll(0, 1, 1, |_| 0)
                .spirit_grounds_binding()
                .is_none()
        );
        let mut saved = serde_json::to_value(NativeDecision::capture(&DailyWorldChanges::roll(
            10,
            1,
            1,
            |_| 0,
        )))?;
        saved
            .as_object_mut()
            .ok_or("decision object")?
            .remove(SPIRIT_GROUNDS);
        let legacy: NativeDecision = serde_json::from_value(saved.clone())?;
        let day = legacy.restore().map_err(|e| format!("{e:?}"))?;
        assert!(day.spirit_grounds_binding().is_none());
        assert_eq!(serde_json::to_value(NativeDecision::capture(&day))?, saved);
        saved[SPIRIT_GROUNDS] = serde_json::json!({"gate": 255, "population": 255});
        assert!(
            serde_json::from_value::<NativeDecision>(saved)?
                .restore()
                .is_err()
        );
        Ok(())
    }
}
