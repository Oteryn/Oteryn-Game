//! Journals registered as data: one typed document per `content/quests/journals/r4_<name>.json`.

use std::{collections::BTreeMap, ops::RangeInclusive};

use serde::Deserialize;

use super::super::{
    JournalPiece, JournalRules, JournalText, QuestJournal, QuestLogCatalogue, QuestLogKind,
    QuestLogMission, QuestLogQuest,
};
use super::QuestLogExclusion;
use crate::quest::{QuestStateCatalogue, crystal_warlord};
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
    /// The journal shows a part of this quest: it may name that quest's tracks, is completed when
    /// every mission is done and also listed when any mission is.
    #[serde(default, deserialize_with = "present")]
    parent_quest: Option<String>,
    /// The journal shows only tracks that durability projects from an account grant, which no
    /// Quest declares.
    #[serde(default)]
    projected: bool,
    /// Takes over the source document's journal of this key, which has no start and no mission or
    /// is excluded.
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
    /// The value from which the mission is done, when its range goes on after it.
    #[serde(default, deserialize_with = "present")]
    done_from: Option<i64>,
    /// One text per value of the range.
    #[serde(default, deserialize_with = "present")]
    stages: Option<Vec<Stage>>,
    /// One plain text for the whole range.
    #[serde(default, deserialize_with = "present")]
    text: Option<String>,
    /// One text with counters for the whole range.
    #[serde(default, deserialize_with = "present")]
    pieces: Option<Vec<Piece>>,
    /// The texts of the mission with this name and range in the source journal of this quest,
    /// which then no longer shows it.
    #[serde(default, deserialize_with = "present")]
    moves_from: Option<String>,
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
    exclusions: &mut Vec<QuestLogExclusion>,
) -> Result<BTreeMap<String, JournalRules>, String> {
    let mut entries: Vec<QuestLogQuest> = Vec::new();
    let mut rules = BTreeMap::new();
    for (name, text) in documents {
        let document: Document =
            serde_json::from_str(text).map_err(|error| format!("{name}: {error}"))?;
        if document.schema != 1 {
            return Err(format!("{name}: journal schema"));
        }
        for row in document.journals {
            let source = journals.len() + exclusions.len();
            journals.retain(|journal| {
                let bound = journal.start.is_some() || !journal.missions.is_empty();
                let replaced = if bound {
                    row.replaces_bound_source
                } else {
                    row.replaces_source
                };
                journal.key != row.key || !replaced
            });
            exclusions.retain(|excluded| {
                excluded.quest != row.key || excluded.mission.is_some() || !row.replaces_source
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
            if source - journals.len() - exclusions.len() != claims {
                return Err(format!("{name}: no source journal to replace: {}", row.key));
            }
            let scope = Scope {
                state,
                quest: &row.key,
                parent: row.parent_quest.as_deref(),
                projected: row.projected,
            };
            if let Some(parent) = scope.parent
                && (row.projected || parent == row.key || state.definition_hash(parent).is_none())
            {
                return Err(format!("{name}: invalid parent quest {parent}"));
            }
            let start = scope
                .bounds(&row.start.track)
                .map_err(|error| format!("{name}: {error}"))?;
            if !start.contains(&row.start.at_least) {
                return Err(format!(
                    "{name}: journal start outside track {}",
                    row.start.track
                ));
            }
            let done_from: BTreeMap<_, _> = row
                .missions
                .iter()
                .filter_map(|mission| Some((mission.name.clone(), mission.done_from?)))
                .collect();
            let missions = row
                .missions
                .into_iter()
                .map(|mission| {
                    lower_mission(&scope, journals, mission)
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
            let own = BTreeMap::from([(
                journal.key.clone(),
                JournalRules {
                    parent: row.parent_quest,
                    projected: row.projected,
                    done_from,
                },
            )]);
            QuestLogCatalogue::with_rules(state, vec![journal.clone()], own.clone())
                .map_err(|error| format!("{name}: journal {}: {error:?}", journal.key))?;
            rules.extend(own);
            entries.push(journal);
        }
    }
    journals.append(&mut entries);
    Ok(rules)
}

/// The tracks that a journal may name.
struct Scope<'a> {
    state: &'a QuestStateCatalogue,
    quest: &'a str,
    parent: Option<&'a str>,
    projected: bool,
}

impl Scope<'_> {
    /// The declared bounds of `track`; a projected track is 0 or 1.
    fn bounds(&self, track: &str) -> Result<RangeInclusive<i64>, String> {
        if self.projected {
            crystal_warlord::TRACKS.contains(&track).then_some(0..=1)
        } else {
            self.state
                .track(track)
                .filter(|found| {
                    found.quest == self.quest || Some(found.quest.as_str()) == self.parent
                })
                .map(|found| found.min..=found.max)
        }
        .ok_or_else(|| format!("unknown journal track {track} for {}", self.quest))
    }
}

fn lower_mission(
    scope: &Scope<'_>,
    journals: &mut [QuestLogQuest],
    mission: Mission,
) -> Result<QuestLogMission, String> {
    let bounds = scope.bounds(&mission.track)?;
    // One blank value past the track keeps a mission open at the last value of the track.
    let past = mission
        .stages
        .iter()
        .flatten()
        .any(|stage| stage.blank && stage.value == mission.end_value);
    let last = mission.end_value.saturating_sub(past.into());
    if mission.start_value < *bounds.start() || last > *bounds.end() {
        return Err(format!("journal range outside track {}", mission.track));
    }
    let name = &mission.name;
    if mission
        .done_from
        .is_some_and(|done| !(mission.start_value..mission.end_value).contains(&done))
    {
        return Err(format!("invalid journal mission {name}: done_from"));
    }
    let range = mission.start_value..=mission.end_value;
    let journal = match (
        mission.moves_from,
        mission.stages,
        mission.text,
        mission.pieces,
    ) {
        (Some(source), None, None, None) => journals
            .iter_mut()
            .find(|journal| journal.key == source)
            .and_then(|journal| {
                let index = journal.missions.iter().position(|moved| {
                    moved.name == *name && (moved.start_value..=moved.end_value) == range
                })?;
                Some(journal.missions.remove(index).journal)
            })
            .ok_or_else(|| format!("no source mission {name} to move from {source}"))?,
        (None, Some(stages), None, None) => lower_stages(scope, name, range, stages)?,
        (None, None, text, pieces) => QuestJournal::Fixed(
            lower_text(scope, text, pieces)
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
    scope: &Scope<'_>,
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
                Some(lower_text(scope, text, pieces).map_err(|error| invalid(&error))?)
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
    scope: &Scope<'_>,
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
                .map(|piece| lower_piece(scope, piece))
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

fn lower_piece(scope: &Scope<'_>, piece: Piece) -> Result<JournalPiece, String> {
    Ok(match piece {
        Piece::Text(text) => JournalPiece::Text(text),
        Piece::Track(track) => {
            scope.bounds(&track)?;
            JournalPiece::Track(track)
        }
        Piece::Percentage { track, total } => {
            if !(1..=*scope.bounds(&track)?.end()).contains(&total) {
                return Err(format!("percentage total outside track {track}"));
            }
            JournalPiece::Percentage { track, total }
        }
    })
}

#[cfg(test)]
#[path = "entry_journals_tests.rs"]
mod tests;
