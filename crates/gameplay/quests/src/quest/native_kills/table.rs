//! The fixed native kill counters are rows in `content/quests/kill-counters/r4_<name>.json`,
//! with the field names of the authored world-death objectives (`qworld.rs`).
use super::Counter;
use crate::quest::{KEY_PREFIX, authored_bindings::kills::DeathArea, valid_quest_key};
use crate::r4_entries::{R4_KILL_COUNTERS, parse_rows};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::OnceLock};

/// The rule that reads a row's counter.
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Counter,
    Fugue,
    GreatDragonHunt,
    PhaseSettlement,
}

/// One row of an entry file. `note` records the source of the counter.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    kind: Kind,
    transition: String,
    creature: String,
    quest: String,
    track: String,
    gate: String,
    maximum: i64,
    #[serde(default)]
    unlock_claim: Option<String>,
    #[serde(default)]
    authored_stage: bool,
    #[serde(default)]
    death_area: Option<DeathArea>,
    /// The hunt is awarded to the eligible roster at the moment of death.
    #[serde(default)]
    credits_party: bool,
    #[serde(default)]
    organisms_task: bool,
    /// The stored stages that a `phase_settlement` row settles, both included.
    #[serde(default)]
    repeat: Option<super::repeat::Repeat>,
    #[serde(default)]
    settles_from: Option<[i64; 2]>,
    #[serde(default, rename = "note")]
    _note: Option<String>,
}

/// The validated rows, each list in the order of the files and their rows.
pub(super) struct Table {
    pub(super) claims: Vec<(&'static str, &'static str)>,
    pub(super) counters: Vec<Counter>,
    pub(super) fugue: Vec<Counter>,
    pub(super) great_dragon_hunt: Vec<Counter>,
    pub(super) phase_settlements: Vec<Counter>,
    pub(super) repeat: Vec<(&'static str, super::repeat::Repeat)>,
    pub(super) settles_from: Vec<(&'static str, i64, i64)>,
    pub(super) credits_party: Vec<&'static str>,
    pub(super) organisms_tasks: Vec<&'static str>,
}

impl Table {
    const fn empty() -> Self {
        Self {
            claims: Vec::new(),
            counters: Vec::new(),
            fugue: Vec::new(),
            great_dragon_hunt: Vec::new(),
            phase_settlements: Vec::new(),
            repeat: Vec::new(),
            settles_from: Vec::new(),
            credits_party: Vec::new(),
            organisms_tasks: Vec::new(),
        }
    }

    fn insert(&mut self, row: Row) -> Result<(), String> {
        for (key, family) in [
            (&row.transition, "quest-transition/"),
            (&row.creature, "creature."),
            (&row.quest, "quest."),
            (&row.track, "quest-progress/"),
            (&row.gate, "quest-progress/"),
        ] {
            let tail = key.strip_prefix(KEY_PREFIX);
            if !tail.is_some_and(|tail| tail.starts_with(family)) || !valid_quest_key(key) {
                return Err(format!("invalid key {key}"));
            }
        }
        if row.maximum <= 0 {
            return Err(format!("invalid maximum {}", row.maximum));
        }
        if row.death_area.is_some_and(|area| !area.valid()) {
            return Err("invalid death area".to_owned());
        }
        // Each flag works only with the rule that reads it.
        if row.organisms_task && row.track != super::ORGANISMS {
            return Err("an organisms_task row counts the organisms track".to_owned());
        }
        if row.kind == Kind::GreatDragonHunt && !row.credits_party {
            return Err("a great_dragon_hunt row credits the party".to_owned());
        }
        if row.authored_stage && row.kind != Kind::Counter {
            return Err("authored_stage needs a counter row".to_owned());
        }
        if let Some(repeat) = &row.repeat
            && (row.kind != Kind::PhaseSettlement
                || row.gate != row.track
                || !repeat.valid(&row.creature, &row.track)
                || self.repeat.iter().any(|(_, rule)| rule.boss == repeat.boss))
        {
            return Err("invalid repeat settlement".into());
        }
        match (row.kind, row.settles_from) {
            (Kind::PhaseSettlement, Some([minimum, maximum]))
                if (0..=maximum).contains(&minimum)
                    && (maximum < row.maximum
                        || (row.repeat.is_some() && maximum == row.maximum)) => {}
            (Kind::PhaseSettlement, _) | (_, Some(_)) => {
                return Err("invalid settles_from".to_owned());
            }
            // The Fugue rule settles the Kesar mission and nothing else.
            (Kind::Fugue, None)
                if row.track != super::fugue::MISSION || row.gate != super::fugue::MISSION =>
            {
                return Err("a fugue row counts the Kesar mission".to_owned());
            }
            _ => {}
        }
        // Counters live as long as the process: each row is kept once.
        let transition = leak(row.transition);
        if let Some(repeat) = row.repeat {
            self.repeat.push((transition, repeat));
        }
        if let Some(claim) = row.unlock_claim {
            if row.kind != Kind::Counter
                || row.authored_stage
                || row.organisms_task
                || row.death_area.is_none()
                || row.track == row.gate
                || !claim.starts_with("oteryn:reward-claim.")
                || !valid_quest_key(&claim)
                || self.claims.iter().any(|(key, _)| *key == claim)
            {
                return Err("invalid or duplicate kill-gated reward claim".into());
            }
            self.claims.push((leak(claim), transition));
        }
        if let Some([minimum, maximum]) = row.settles_from {
            self.settles_from.push((transition, minimum, maximum));
        }
        if row.credits_party {
            self.credits_party.push(transition);
        }
        if row.organisms_task {
            self.organisms_tasks.push(transition);
        }
        let list = match row.kind {
            Kind::Counter => &mut self.counters,
            Kind::Fugue => &mut self.fugue,
            Kind::GreatDragonHunt => &mut self.great_dragon_hunt,
            Kind::PhaseSettlement => &mut self.phase_settlements,
        };
        list.push(Counter {
            transition,
            creature: leak(row.creature),
            quest: leak(row.quest),
            track: leak(row.track),
            gate: leak(row.gate),
            maximum: row.maximum,
            authored_stage: row.authored_stage,
            world_change: None,
            death_area: row.death_area,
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
    TABLE.get_or_init(|| parse(R4_KILL_COUNTERS))
}

/// The lookups cannot report an invalid document, so the loader refuses it first.
pub(in crate::quest) fn check() -> Result<(), String> {
    for (_, repeat) in &loaded().as_ref().map_err(Clone::clone)?.repeat {
        if crate::quest::entry_cooldowns::of_boss(&repeat.boss).is_none() {
            return Err(format!("missing room cooldown for {}", repeat.boss));
        }
    }
    Ok(())
}

pub(super) fn get() -> &'static Table {
    static EMPTY: Table = Table::empty();
    loaded().as_ref().unwrap_or(&EMPTY)
}

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;
