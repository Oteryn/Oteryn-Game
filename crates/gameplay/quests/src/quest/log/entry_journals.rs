//! Journals registered as data: one typed document per `content/quests/journals/r4_<name>.json`.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::super::{
    JournalText, QuestJournal, QuestLogCatalogue, QuestLogKind, QuestLogMission, QuestLogQuest,
};
use crate::quest::{QuestStateCatalogue, QuestTrack};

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
    /// Takes over the source document's journal of this key, which has no start and no mission.
    #[serde(default)]
    replaces_source: bool,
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

/// Add every entry row to the hand-listed journals. A row never replaces a journal with a start
/// or a mission.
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
            if row.replaces_source {
                journals.retain(|journal| {
                    journal.key != row.key
                        || journal.start.is_some()
                        || !journal.missions.is_empty()
                });
            }
            if journals.iter().any(|journal| journal.key == row.key) {
                return Err(format!("{name}: duplicate journal {}", row.key));
            }
            let start = admitted(state, &row.start.track, &row.key)
                .map_err(|error| format!("{name}: {error}"))?;
            if !(start.min..=start.max).contains(&row.start.at_least) {
                return Err(format!(
                    "{name}: journal start outside track {}",
                    row.start.track
                ));
            }
            let missions = row
                .missions
                .into_iter()
                .map(|mission| {
                    admitted(state, &mission.track, &row.key)
                        .and_then(|track| lower_mission(mission, track))
                        .map_err(|error| format!("{name}: {error}"))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let journal = QuestLogQuest {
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
            };
            // The merged catalogue applies the same bounds but cannot name the document.
            QuestLogCatalogue::new(state, vec![journal.clone()])
                .map_err(|error| format!("{name}: journal {}: {error:?}", journal.key))?;
            journals.push(journal);
        }
    }
    Ok(())
}

fn admitted<'a>(
    state: &'a QuestStateCatalogue,
    track: &str,
    quest: &str,
) -> Result<&'a QuestTrack, String> {
    state
        .track(track)
        .filter(|admitted| admitted.quest == quest)
        .ok_or_else(|| format!("unknown journal track {track} for {quest}"))
}

/// Every value of the range needs a text: the log shows a value without one as a blank mission.
fn lower_mission(mission: Mission, track: &QuestTrack) -> Result<QuestLogMission, String> {
    if mission.start_value < track.min || mission.end_value > track.max {
        return Err(format!("journal range outside track {}", mission.track));
    }
    let mut stages = BTreeMap::new();
    for Stage { value, text } in mission.stages {
        if text.trim().is_empty()
            || !(mission.start_value..=mission.end_value).contains(&value)
            || stages.insert(value, JournalText::Text(text)).is_some()
        {
            return Err(format!("invalid journal stage {value} of {}", mission.name));
        }
    }
    // The stages are distinct and inside the range, so their number proves the coverage.
    let covered = stages.len().checked_sub(1).map(u64::try_from);
    if covered != Some(Ok(mission.end_value.abs_diff(mission.start_value))) {
        return Err(format!("missing journal stage of {}", mission.name));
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
