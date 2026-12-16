//! Reset-selected map encounters share the daily decision and the existing spawn owner.
use serde::Deserialize;
use std::sync::LazyLock;

pub type Cell = (u16, u16, i8);

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct Encounter {
    pub key: String,
    slot: u8,
    open_permille: u16,
    pub open_layer: String,
    pub sealed_layer: String,
    pub entry: (Cell, Cell),
    pub exit: (Cell, Cell),
    pub home: Cell,
    pub creature: String,
    pub respawn_ms: u64,
    pub achievement: String,
    pub kill_goal: u32,
}

#[derive(Deserialize)]
struct Source {
    encounters: Vec<Encounter>,
}

pub fn definitions() -> &'static [Encounter] {
    static SOURCE: LazyLock<Vec<Encounter>> = LazyLock::new(|| {
        let Ok(source) = serde_json::from_str::<Source>(include_str!(
            "../../../../../content/encounters/world-changes/layers.json"
        )) else {
            return Vec::new();
        };
        if source.encounters.iter().enumerate().any(|(i, encounter)| {
            encounter.slot >= 32
                || encounter.open_permille > 1000
                || encounter.kill_goal == 0
                || encounter.respawn_ms == 0
                || source.encounters[..i]
                    .iter()
                    .any(|other| other.slot == encounter.slot || other.key == encounter.key)
        }) {
            return Vec::new();
        }
        source.encounters
    });
    &SOURCE
}

impl Encounter {
    pub fn is_open(&self, selection: u64) -> bool {
        self.layer(selection) == Some(self.open_layer.as_str())
    }

    pub fn layer(&self, selection: u64) -> Option<&str> {
        match (selection >> (2 * self.slot)) & 3 {
            1 => Some(&self.sealed_layer),
            2 => Some(&self.open_layer),
            _ => None,
        }
    }

    /// A roaming boss remains a member by its admitted home, never its corpse tile.
    pub fn owns_spawn(&self, creature: &str, home: Cell) -> bool {
        self.creature == creature && self.home == home
    }

    pub fn admits_entry(&self, credited_kills: u32) -> bool {
        credited_kills < self.kill_goal
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passage {
    Entry(&'static Encounter),
    Exit(Cell),
}

/// Resolve an exact passage from the map owner's current composed layers.
pub fn passage_at(layers: &[String], cell: Cell) -> Option<Passage> {
    definitions().iter().find_map(|encounter| {
        let open = layers.contains(&encounter.open_layer);
        if open && encounter.entry.0 == cell {
            Some(Passage::Entry(encounter))
        } else if (open || layers.contains(&encounter.sealed_layer)) && encounter.exit.0 == cell {
            Some(Passage::Exit(encounter.exit.1))
        } else {
            None
        }
    })
}

pub(crate) fn select(epoch: u64, mut draw: impl FnMut(&str) -> u64) -> u64 {
    if epoch == 0 {
        return 0;
    }
    definitions().iter().fold(0, |selection, encounter| {
        let open =
            (u128::from(draw(&encounter.key)) * 1000) >> 64 < u128::from(encounter.open_permille);
        selection | ((if open { 2 } else { 1 }) << (2 * encounter.slot))
    })
}

pub(crate) fn valid(selection: u64) -> bool {
    let admitted = definitions()
        .iter()
        .fold(0, |mask, encounter| mask | (3 << (2 * encounter.slot)));
    selection & !admitted == 0
        && definitions()
            .iter()
            .all(|encounter| (selection >> (2 * encounter.slot)) & 3 != 3)
}

pub(crate) fn empty(selection: &u64) -> bool {
    *selection == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daily::DailyWorldChanges;
    use crate::decision::NativeDecision;

    #[test]
    fn spider_nest_membership_survives_reload_and_rejects_other_homes() -> Result<(), String> {
        let encounter = definitions()
            .iter()
            .find(|entry| entry.key == "spider_nest")
            .ok_or("Spider Nest recipe")?;
        let open = DailyWorldChanges::roll(1, 1, 1, |_| 0);
        let mut stored =
            serde_json::to_value(NativeDecision::capture(&open)).map_err(|e| e.to_string())?;
        let reload = |value| {
            serde_json::from_value::<NativeDecision>(value)
                .map_err(|e| e.to_string())?
                .restore()
                .map_err(|e| format!("{e:?}"))
        };
        assert!(encounter.is_open(reload(stored.clone())?.encounters));

        let (x, y, z) = encounter.home;
        assert!(encounter.owns_spawn(&encounter.creature, encounter.home));
        assert!(!encounter.owns_spawn(&encounter.creature, (x - 1, y, z)));
        assert!(!encounter.owns_spawn("oteryn:creature.giant_spider", encounter.home));
        assert!(encounter.admits_entry(encounter.kill_goal - 1));
        assert!(!encounter.admits_entry(encounter.kill_goal));

        stored["encounters"] = serde_json::json!(3 << (2 * encounter.slot));
        assert!(reload(stored.clone()).is_err());
        stored
            .as_object_mut()
            .ok_or("stored reset object")?
            .remove("encounters");
        assert!(encounter.layer(reload(stored)?.encounters).is_none());
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn spider_nest_passage_follows_selected_layer_with_sealed_day_egress() -> Result<(), String> {
    let encounter = definitions()
        .iter()
        .find(|entry| entry.key == "spider_nest")
        .ok_or("Spider Nest recipe")?;
    let open = std::slice::from_ref(&encounter.open_layer);
    let sealed = std::slice::from_ref(&encounter.sealed_layer);
    assert_eq!(
        passage_at(open, encounter.entry.0),
        Some(Passage::Entry(encounter))
    );
    assert_eq!(passage_at(sealed, encounter.entry.0), None);
    assert_eq!(passage_at(&[], encounter.entry.0), None);
    for layers in [open, sealed] {
        assert_eq!(
            passage_at(layers, encounter.exit.0),
            Some(Passage::Exit(encounter.exit.1))
        );
    }
    Ok(())
}
