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

struct Task {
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
    let mut keys = BTreeSet::new();
    for (name, row) in parse_rows::<Row>(documents)? {
        if row.quota <= 0 || row.creatures.is_empty() || !keys.insert(row.key.clone()) {
            return Err(format!("{name}: invalid hunting task {}", row.key));
        }
        let task = Task {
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
                "oteryn:quest-transition/native-kills/hunting-tasks/{}/{short}",
                task.key
            ));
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
    let text = |line: &str| JournalText::Text(line.into());
    let end_value = match task.key {
        "necromancers" => {
            let repeat = tasks()
                .iter()
                .find(|task| task.phase == LUGRI_REPEAT_PHASE)?;
            stages.insert(2, text("If you dare, you can try finding and fighting Necropharus in his Halls of Sacrifice, deep under Drefia. Note that this will be the only time you're allowed to enter his room, so be well prepared."));
            stages.insert(
                3,
                text("You faced Necropharus. Go back to Lugri if you like."),
            );
            stages.insert(4, hunt_text(repeat));
            stages.insert(5, text("You've finished this task - for now. If you want to kill the different necromancers and priestesses again for an experience and money bonus, talk to Lugri about this task."));
            5
        }
        "minotaurs" => {
            stages.insert(2, text("Budrik found the hideout of The Horned Fox! You have a single chance of bringing him down. Go for it."));
            stages.insert(3, text("You have slain 5000 minotaurs and fought The Horned Fox for Budrik and the whole dwarven kind."));
            3
        }
        "blue-djinns" | "green-djinns" => {
            let (boss, creatures) = if task.key == "blue-djinns" {
                ("Fahim the wise", "blue djinns or Marid")
            } else {
                ("Merikh the Slaughterer", "green djinns or Efreet")
            };
            stages.insert(
                2,
                text(&format!(
                    "If you dare, you can try finding and fighting {boss}."
                )),
            );
            stages.insert(
                3,
                text(&format!("You faced {boss}. Go back to {}.", task.report_to)),
            );
            stages.insert(4, text(&format!("You've finished this task. If you want to kill {creatures} again, talk to {} about this task.", task.report_to)));
            4
        }
        "pirates" => {
            stages.insert(2, text("You succesfully killed 3000 pirates. Striker sent you to find the secret hideout of the pirate leaders on Nargor and vanquish whoever you find inside."));
            stages.insert(3, text("You discovered the secret hideout of a pirate leader. Talk to Ray Striker if you like."));
            stages.insert(4, text("You succesfully killed 3000 pirates."));
            4
        }
        "trolls" | "goblins" | "rotworms" | "cyclops" => {
            let level = match task.key {
                "cyclops" => 60,
                "rotworms" => 40,
                _ => 20,
            };
            stages.insert(2, text(&format!("You succesfully killed {} {}. As long as you are level {level} or lower, you may repeat this task by talking to Daniel Steelsoul about it.", task.quota, task.key)));
            2
        }
        _ => {
            stages.insert(
                2,
                JournalText::Text(format!("You reported this hunt to {}.", task.report_to)),
            );
            2
        }
    };
    Some(QuestLogMission {
        name: name.into(),
        track: task.phase.into(),
        start_value: 1,
        end_value,
        journal: QuestJournal::PerStage(stages),
    })
}

const LUGRI_PHASE: &str = "oteryn:quest-progress/hunting-tasks/necromancers/phase";
const LUGRI_REPEAT_PHASE: &str = "oteryn:quest-progress/hunting-tasks/necromancers-repeat/phase";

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
    if value == 0
        && let Some(task) = tasks().iter().find(|task| task.phase == phase)
    {
        match task.key {
            "blue-djinns" | "green-djinns" if facts.track_value(task.count) == Some(task.quota) => {
                let bounty = format!(
                    "oteryn:quest-progress/hunting-tasks/{}/bounty-due",
                    task.key
                );
                return if facts.track_value(&bounty) == Some(1) {
                    3
                } else {
                    4
                };
            }
            "pirates"
                if facts
                    .track_value("oteryn:quest-progress/hunting-tasks/pirates/boss-visits")
                    .unwrap_or(0)
                    > 0 =>
            {
                return if facts.pirate_repeat_reported() { 4 } else { 3 };
            }
            _ => {}
        }
    }
    if phase == LUGRI_PHASE && value == 3 {
        if facts.track_value(LUGRI_REPEAT_PHASE) == Some(1) {
            return 4;
        }
        if facts.track_value("oteryn:quest-progress/hunting-tasks/necromancers-repeat/count")
            == Some(1000)
        {
            return 5;
        }
    }
    value
}
