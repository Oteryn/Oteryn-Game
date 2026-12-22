//! The native kill objectives are rows in `content/quests/kill-objectives/r4_<name>.json`.
use super::{KillObjective, PHASE, QUEST};
use crate::quest::{KEY_PREFIX, valid_quest_key};
use crate::r4_entries::{R4_KILL_OBJECTIVES, parse_rows};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::OnceLock};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Objective,
    /// Credited to the eligible party within the bounds.
    PartyHunt,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Counter {
    track: String,
    maximum: i64,
}

/// One row of an entry file. `note` records the source of the objective.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    kind: Kind,
    transition: String,
    quest: String,
    phase_track: String,
    phase_before: i64,
    phase_after: i64,
    creature: String,
    #[serde(default)]
    counter: Option<Counter>,
    minimum: (i32, i32, i16),
    maximum: (i32, i32, i16),
    #[serde(default, rename = "note")]
    _note: Option<String>,
}

/// The validated rows by kind, each in the order of the files and their rows.
pub(super) struct Table {
    pub(super) objectives: Vec<KillObjective>,
    pub(super) party_hunts: Vec<KillObjective>,
}

impl Table {
    const fn empty() -> Self {
        Self {
            objectives: Vec::new(),
            party_hunts: Vec::new(),
        }
    }

    fn insert(&mut self, row: Row) -> Result<(), String> {
        let counter_track = row.counter.as_ref().map(|counter| &counter.track);
        for (key, family) in [
            (&row.transition, "quest-transition/"),
            (&row.quest, "quest."),
            (&row.phase_track, "quest-progress/"),
            (&row.creature, "creature."),
        ]
        .into_iter()
        .chain(counter_track.map(|track| (track, "quest-progress/")))
        {
            let tail = key.strip_prefix(KEY_PREFIX);
            if !tail.is_some_and(|tail| tail.starts_with(family)) || !valid_quest_key(key) {
                return Err(format!("invalid key {key}"));
            }
        }
        if row
            .counter
            .as_ref()
            .is_some_and(|counter| counter.maximum <= 0)
        {
            return Err("invalid counter maximum".to_owned());
        }
        if row.minimum.0 > row.maximum.0
            || row.minimum.1 > row.maximum.1
            || row.minimum.2 > row.maximum.2
        {
            return Err("invalid bounds".to_owned());
        }
        // Only the Elvenbane phase moves; any other row waits for phase 1 and leaves it.
        let phase = (row.phase_track.as_str(), row.phase_before, row.phase_after);
        if (row.quest == QUEST) != (phase.0 == PHASE)
            || (row.quest != QUEST && (phase.1, phase.2) != (1, 1))
        {
            return Err(format!("invalid phase of {}", row.quest));
        }
        let list = match row.kind {
            Kind::Objective => &mut self.objectives,
            Kind::PartyHunt => &mut self.party_hunts,
        };
        // Objectives live as long as the process: each row is kept once.
        list.push(KillObjective {
            transition: leak(row.transition),
            quest: leak(row.quest),
            phase_track: leak(row.phase_track),
            phase_before: row.phase_before,
            phase_after: row.phase_after,
            creature: leak(row.creature),
            counter: row
                .counter
                .map(|counter| (leak(counter.track), counter.maximum)),
            minimum: row.minimum,
            maximum: row.maximum,
        });
        Ok(())
    }
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn parse(documents: &[(&str, &str)]) -> Result<Table, String> {
    let mut table = Table::empty();
    let mut transitions = BTreeSet::new();
    for document in documents {
        let rows = parse_rows::<Row>(std::slice::from_ref(document))?;
        for (number, (name, row)) in rows.into_iter().enumerate() {
            let refused = |error: String| format!("{name}: {error} at row {}", number + 1);
            if !transitions.insert(row.transition.clone()) {
                return Err(refused(format!("duplicate transition {}", row.transition)));
            }
            table.insert(row).map_err(refused)?;
        }
    }
    Ok(table)
}

fn loaded() -> &'static Result<Table, String> {
    static TABLE: OnceLock<Result<Table, String>> = OnceLock::new();
    TABLE.get_or_init(|| parse(R4_KILL_OBJECTIVES))
}

/// The lookups cannot report an invalid document, so the loader refuses it first.
pub(in crate::quest) fn check() -> Result<(), String> {
    loaded().as_ref().map(|_| ()).map_err(Clone::clone)
}

pub(super) fn get() -> &'static Table {
    static EMPTY: Table = Table::empty();
    loaded().as_ref().unwrap_or(&EMPTY)
}

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;
