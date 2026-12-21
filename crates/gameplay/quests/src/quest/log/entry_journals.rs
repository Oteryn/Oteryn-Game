//! Journals registered as data: one typed document per `content/quests/journals/r4_<name>.json`.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::super::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};
use crate::quest::QuestStateCatalogue;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    journals: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    key: String,
    title: String,
    kind: Kind,
    start: Start,
    missions: Vec<Mission>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Storyline,
    RewardOnly,
    ScriptOnly,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    track: String,
    at_least: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mission {
    name: String,
    track: String,
    start_value: i64,
    end_value: i64,
    stages: Vec<Stage>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    value: i64,
    text: String,
}

/// Add every entry row to the hand-listed journals. A row never replaces a journal.
pub(super) fn append(
    documents: &[(&str, &str)],
    state: &QuestStateCatalogue,
    journals: &mut Vec<QuestLogQuest>,
) -> Result<(), String> {
    for (name, text) in documents {
        let document: Document =
            serde_json::from_str(text).map_err(|error| format!("{name}: {error}"))?;
        if document.schema != 1 {
            return Err(format!("{name}: journal schema"));
        }
        for row in document.journals {
            if journals.iter().any(|journal| journal.key == row.key) {
                return Err(format!("{name}: duplicate journal {}", row.key));
            }
            for track in std::iter::once(&row.start.track)
                .chain(row.missions.iter().map(|mission| &mission.track))
            {
                if state
                    .track(track)
                    .is_none_or(|admitted| admitted.quest != row.key)
                {
                    return Err(format!(
                        "{name}: unknown journal track {track} for {}",
                        row.key
                    ));
                }
            }
            let missions = row
                .missions
                .into_iter()
                .map(|mission| lower_mission(mission).map_err(|error| format!("{name}: {error}")))
                .collect::<Result<Vec<_>, String>>()?;
            journals.push(QuestLogQuest {
                key: row.key,
                title: row.title,
                kind: match row.kind {
                    Kind::Storyline => QuestLogKind::Storyline,
                    Kind::RewardOnly => QuestLogKind::RewardOnly,
                    Kind::ScriptOnly => QuestLogKind::ScriptOnly,
                },
                shown_in_quest_log: true,
                start: Some((row.start.track, row.start.at_least)),
                hide_when_completed: false,
                missions,
            });
        }
    }
    Ok(())
}

fn lower_mission(mission: Mission) -> Result<QuestLogMission, String> {
    let mut stages = BTreeMap::new();
    for Stage { value, text } in mission.stages {
        if !(mission.start_value..=mission.end_value).contains(&value)
            || stages.insert(value, JournalText::Text(text)).is_some()
        {
            return Err(format!("invalid journal stage {value} of {}", mission.name));
        }
    }
    Ok(QuestLogMission {
        name: mission.name,
        track: mission.track,
        start_value: mission.start_value,
        end_value: mission.end_value,
        journal: QuestJournal::PerStage(stages),
    })
}

#[cfg(test)]
#[path = "entry_journals_tests.rs"]
mod tests;
