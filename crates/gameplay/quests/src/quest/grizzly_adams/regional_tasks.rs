//! Crystal 201189f, killing_in_the_name_of.lua:72–212 and
//! creaturescripts_monster_kill.lua:59–77. These hunts share the Quest
//! journal and the native party death owner with the Paw and Fur hunts.

use crate::quest::log::{JournalPiece, JournalText, QuestJournal, QuestLogMission};
use crate::quest::native_kills::Counter;
use crate::r4_entries::{R4_HUNTING_TASKS, parse_rows};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

const QUEST: &str = super::QUEST;

/// One row of `content/quests/hunting-tasks`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    key: String,
    source_track: String,
    phase: String,
    count: String,
    quota: i64,
    report_to: String,
    creatures: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    task: &'static str,
    stages: Vec<Stage>,
    projection: Option<Projection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    stage: i64,
    text: &'static str,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Projection {
    Bounty {
        track: &'static str,
        due: i64,
        reported: i64,
    },
    Pirate {
        track: &'static str,
        visited: i64,
        reported: i64,
    },
    Repeat {
        task: &'static str,
        after: i64,
        hunting: i64,
        finished: i64,
    },
}

struct Task {
    journal: Option<Journal>,
    key: &'static str,
    source_track: &'static str,
    phase: &'static str,
    count: &'static str,
    quota: i64,
    report_to: &'static str,
}

#[derive(Default)]
struct Table {
    tasks: Vec<Task>,
    counters: Vec<Counter>,
}

// The rows live as long as the process: each text is kept once.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn parse(documents: &[(&str, &str)]) -> Result<Table, String> {
    let mut table = Table::default();
    let journals: Vec<Journal> = serde_json::from_str(include_str!(
        "../../../../../../content/quests/regional-hunt-journals.json"
    ))
    .map_err(|e| e.to_string())?;
    let mut by_task = BTreeMap::new();
    for journal in journals {
        let mut stages = BTreeSet::from([1]);
        if journal.stages.is_empty()
            || journal
                .stages
                .iter()
                .any(|row| row.stage <= 1 || row.text.is_empty() || !stages.insert(row.stage))
        {
            return Err(format!("invalid journal stages for {}", journal.task));
        }
        let valid = match journal.projection {
            Some(Projection::Repeat {
                after,
                hunting,
                finished,
                ..
            }) => stages.contains(&after) && stages.contains(&finished) && stages.insert(hunting),
            Some(Projection::Bounty {
                due,
                reported,
                track,
            }) => !track.is_empty() && stages.contains(&due) && stages.contains(&reported),
            Some(Projection::Pirate {
                visited,
                reported,
                track,
            }) => !track.is_empty() && stages.contains(&visited) && stages.contains(&reported),
            None => true,
        };
        if !valid
            || !stages.iter().copied().eq(1..=stages.len() as i64)
            || by_task.insert(journal.task, journal).is_some()
        {
            return Err("invalid or duplicate regional journal".into());
        }
    }
    let mut keys = BTreeSet::new();
    let mut transitions = BTreeSet::new();
    for (name, row) in parse_rows::<Row>(documents)? {
        if row.quota <= 0 || row.creatures.is_empty() || !keys.insert(row.key.clone()) {
            return Err(format!("{name}: invalid hunting task {}", row.key));
        }
        let task = Task {
            journal: by_task.remove(row.key.as_str()),
            key: leak(row.key),
            source_track: leak(row.source_track),
            phase: leak(row.phase),
            count: leak(row.count),
            quota: row.quota,
            report_to: leak(row.report_to),
        };
        for creature in row.creatures {
            let short = creature
                .strip_prefix("oteryn:creature.")
                .ok_or_else(|| format!("{name}: invalid creature {creature}"))?;
            let transition = leak(format!(
                "{}{}/{short}",
                super::GRIZZLY.regional_prefix,
                task.key
            ));
            if !transitions.insert(transition) {
                return Err(format!("{name}: duplicate hunting counter {transition}"));
            }
            table.counters.push(Counter {
                transition,
                creature: leak(creature),
                quest: QUEST,
                track: task.count,
                gate: task.phase,
                maximum: task.quota,
                authored_stage: false,
                world_change: None,
                death_area: None,
            });
        }
        table.tasks.push(task);
    }
    if !by_task.is_empty() || table.tasks.iter().any(|row| {
        matches!(row.journal.as_ref().and_then(|j|j.projection.as_ref()),Some(Projection::Repeat {task,..}) if !keys.contains(*task))
    }) {
        return Err("unknown regional journal task".into());
    }
    Ok(table)
}

static TABLE: LazyLock<Result<Table, String>> = LazyLock::new(|| parse(R4_HUNTING_TASKS));

/// The lookups cannot report an invalid document, so the loader refuses it first.
pub(in crate::quest) fn check() -> Result<(), String> {
    TABLE.as_ref().map(|_| ()).map_err(Clone::clone)
}

fn tasks() -> &'static [Task] {
    TABLE.as_ref().map_or(&[], |table| table.tasks.as_slice())
}

pub(crate) fn counters() -> &'static [Counter] {
    TABLE
        .as_ref()
        .map_or(&[], |table| table.counters.as_slice())
}

pub(super) fn journal(name: &str, source_track: &str) -> Option<QuestLogMission> {
    let task = tasks()
        .iter()
        .find(|task| task.source_track == source_track)?;
    let mut stages = BTreeMap::from([(1, hunt_text(task))]);
    if let Some(journal) = &task.journal {
        for row in &journal.stages {
            stages.insert(row.stage, JournalText::Text(row.text.into()));
        }
        if let Some(Projection::Repeat {
            task: key, hunting, ..
        }) = journal.projection
        {
            let repeat = tasks().iter().find(|row| row.key == key)?;
            stages.insert(hunting, hunt_text(repeat));
        }
    } else {
        stages.insert(
            2,
            JournalText::Text(format!("You reported this hunt to {}.", task.report_to)),
        );
    }
    let end_value = *stages.last_key_value()?.0;
    Some(QuestLogMission {
        name: name.into(),
        track: task.phase.into(),
        start_value: 1,
        end_value,
        journal: QuestJournal::PerStage(stages),
    })
}

fn hunt_text(task: &Task) -> JournalText {
    JournalText::Template(vec![
        JournalPiece::Text("Hunted ".into()),
        JournalPiece::Track(task.count.into()),
        JournalPiece::Text(format!(
            "/{}. Report to {} after the hunt.",
            task.quota, task.report_to
        )),
    ])
}

/// The source journal has one stable slot for each NPC across boss entry and repeat hunts.
pub(crate) fn journal_value(
    phase: &str,
    value: i64,
    facts: &(impl crate::quest::log::QuestLogFacts + ?Sized),
) -> i64 {
    let Some(task) = tasks().iter().find(|row| row.phase == phase) else {
        return value;
    };
    match task
        .journal
        .as_ref()
        .and_then(|journal| journal.projection.as_ref())
    {
        Some(Projection::Bounty {
            track,
            due,
            reported,
        }) if value == 0 && facts.track_value(task.count) == Some(task.quota) => {
            if facts.track_value(track) == Some(1) {
                *due
            } else {
                *reported
            }
        }
        Some(Projection::Pirate {
            track,
            visited,
            reported,
        }) if value == 0 && facts.track_value(track).unwrap_or(0) > 0 => {
            if facts.pirate_repeat_reported() {
                *reported
            } else {
                *visited
            }
        }
        Some(Projection::Repeat {
            task: key,
            after,
            hunting,
            finished,
        }) if value == *after => {
            let Some(repeat) = tasks().iter().find(|row| row.key == *key) else {
                return value;
            };
            if facts.track_value(repeat.phase) == Some(1) {
                *hunting
            } else if facts.track_value(repeat.count) == Some(repeat.quota) {
                *finished
            } else {
                value
            }
        }
        _ => value,
    }
}

#[test]
fn shipped_hunts_have_complete_journals_and_unique_counters() -> Result<(), String> {
    check()?;
    for task in tasks() {
        assert!(task.journal.is_some(), "missing journal for {}", task.key);
        let mission = journal("hunt", task.source_track).ok_or("regional journal")?;
        assert_eq!(mission.track, task.phase);
        let QuestJournal::PerStage(stages) = mission.journal else {
            return Err("expected regional stages".into());
        };
        assert!(
            stages
                .keys()
                .copied()
                .eq(mission.start_value..=mission.end_value)
        );
    }
    Ok(())
}
