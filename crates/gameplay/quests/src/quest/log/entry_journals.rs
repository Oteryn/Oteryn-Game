//! Journals registered as data: one typed document per `content/quests/journals/r4_<name>.json`.

use std::{collections::BTreeMap, ops::RangeInclusive};

use serde::Deserialize;

use super::super::{
    JournalPiece, JournalText, QuestJournal, QuestLogCatalogue, QuestLogKind, QuestLogMission,
    QuestLogQuest,
};
use crate::quest::{QuestStateCatalogue, QuestTrack};
use crate::r4_entries::present;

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
    /// Takes over the source document's journal of this key, with its start and its missions.
    #[serde(default)]
    replaces_bound_source: bool,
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
    /// One text per value of the range.
    #[serde(default, deserialize_with = "present")]
    stages: Option<Vec<Stage>>,
    /// One plain text for the whole range.
    #[serde(default, deserialize_with = "present")]
    text: Option<String>,
    /// One text with counters for the whole range.
    #[serde(default, deserialize_with = "present")]
    pieces: Option<Vec<Piece>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    value: i64,
    /// Stands in place of a text: the mission shows none at this value.
    #[serde(default)]
    blank: bool,
    #[serde(default, deserialize_with = "present")]
    text: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pieces: Option<Vec<Piece>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Piece {
    Text(String),
    /// The track's value in decimal.
    Track(String),
    /// The track's value as a whole percentage of the total.
    Percentage {
        track: String,
        total: i64,
    },
}

const ONE_FORM: &str = "exactly one text form is required";

/// Add every entry row to the hand-listed journals. A row replaces a source journal only when it
/// says whether that journal has a start or a mission, and never replaces another entry.
pub(super) fn append(
    documents: &[(&str, &str)],
    state: &QuestStateCatalogue,
    journals: &mut Vec<QuestLogQuest>,
) -> Result<(), String> {
    let mut entries: Vec<QuestLogQuest> = Vec::new();
    for (name, text) in documents {
        let document: Document =
            serde_json::from_str(text).map_err(|error| format!("{name}: {error}"))?;
        if document.schema != 1 {
            return Err(format!("{name}: journal schema"));
        }
        for row in document.journals {
            let source = journals.len();
            journals.retain(|journal| {
                let bound = journal.start.is_some() || !journal.missions.is_empty();
                let replaced = if bound {
                    row.replaces_bound_source
                } else {
                    row.replaces_source
                };
                journal.key != row.key || !replaced
            });
            if journals
                .iter()
                .chain(&entries)
                .any(|journal| journal.key == row.key)
            {
                return Err(format!("{name}: duplicate journal {}", row.key));
            }
            // Journal keys are unique, so a row that makes both claims fails here too.
            let claims = usize::from(row.replaces_source) + usize::from(row.replaces_bound_source);
            if source - journals.len() != claims {
                return Err(format!("{name}: no source journal to replace: {}", row.key));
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
                    lower_mission(state, &row.key, mission)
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
            entries.push(journal);
        }
    }
    journals.append(&mut entries);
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

fn lower_mission(
    state: &QuestStateCatalogue,
    quest: &str,
    mission: Mission,
) -> Result<QuestLogMission, String> {
    let track = admitted(state, &mission.track, quest)?;
    // One blank value past the track keeps a mission open at the last value of the track.
    let past = mission
        .stages
        .iter()
        .flatten()
        .any(|stage| stage.blank && stage.value == mission.end_value);
    let last = mission.end_value.saturating_sub(past.into());
    if mission.start_value < track.min || last > track.max {
        return Err(format!("journal range outside track {}", mission.track));
    }
    let name = &mission.name;
    let journal = match (mission.stages, mission.text, mission.pieces) {
        (Some(stages), None, None) => {
            let range = mission.start_value..=mission.end_value;
            lower_stages(state, quest, name, range, stages)?
        }
        (None, text, pieces) => QuestJournal::Fixed(
            lower_text(state, quest, text, pieces)
                .map_err(|error| format!("invalid journal mission {name}: {error}"))?,
        ),
        _ => return Err(format!("invalid journal mission {name}: {ONE_FORM}")),
    };
    Ok(QuestLogMission {
        name: mission.name,
        track: mission.track,
        start_value: mission.start_value,
        end_value: mission.end_value,
        journal,
    })
}

/// Every value of the range needs a row: the log shows a value without a text as a blank mission,
/// so the entry says where it means that.
fn lower_stages(
    state: &QuestStateCatalogue,
    quest: &str,
    mission: &str,
    range: RangeInclusive<i64>,
    rows: Vec<Stage>,
) -> Result<QuestJournal, String> {
    let mut stages = BTreeMap::new();
    for stage in rows {
        let value = stage.value;
        let invalid = |error: &str| format!("invalid journal stage {value} of {mission}: {error}");
        let text = match (stage.blank, stage.text, stage.pieces) {
            (true, None, None) => None,
            (true, ..) => return Err(invalid(ONE_FORM)),
            (false, text, pieces) => {
                Some(lower_text(state, quest, text, pieces).map_err(|error| invalid(&error))?)
            }
        };
        if !range.contains(&value) || stages.insert(value, text).is_some() {
            return Err(invalid("outside the range or repeated"));
        }
    }
    // The stages are distinct and inside the range, so their number proves the coverage.
    let covered = stages.len().checked_sub(1).map(u64::try_from);
    if covered != Some(Ok(range.end().abs_diff(*range.start()))) {
        return Err(format!("missing journal stage of {mission}"));
    }
    let stages: BTreeMap<_, _> = stages
        .into_iter()
        .filter_map(|(value, text)| Some((value, text?)))
        .collect();
    if stages.is_empty() {
        return Err(format!("no journal text of {mission}"));
    }
    Ok(QuestJournal::PerStage(stages))
}

fn lower_text(
    state: &QuestStateCatalogue,
    quest: &str,
    text: Option<String>,
    pieces: Option<Vec<Piece>>,
) -> Result<JournalText, String> {
    let is_blank = |text: &str| text.trim().is_empty();
    let (lowered, blank) = match (text, pieces) {
        (Some(text), None) => {
            let blank = is_blank(&text);
            (JournalText::Text(text), blank)
        }
        (None, Some(pieces)) => {
            let blank = pieces
                .iter()
                .all(|piece| matches!(piece, Piece::Text(text) if is_blank(text)));
            let pieces = pieces
                .into_iter()
                .map(|piece| lower_piece(state, quest, piece))
                .collect::<Result<Vec<_>, String>>()?;
            (JournalText::Template(pieces), blank)
        }
        _ => return Err(ONE_FORM.into()),
    };
    if blank {
        return Err("blank text".into());
    }
    Ok(lowered)
}

fn lower_piece(
    state: &QuestStateCatalogue,
    quest: &str,
    piece: Piece,
) -> Result<JournalPiece, String> {
    Ok(match piece {
        Piece::Text(text) => JournalPiece::Text(text),
        Piece::Track(track) => {
            admitted(state, &track, quest)?;
            JournalPiece::Track(track)
        }
        Piece::Percentage { track, total } => {
            if !(1..=admitted(state, &track, quest)?.max).contains(&total) {
                return Err(format!("percentage total outside track {track}"));
            }
            JournalPiece::Percentage { track, total }
        }
    })
}

#[cfg(test)]
#[path = "entry_journals_tests.rs"]
mod tests;
