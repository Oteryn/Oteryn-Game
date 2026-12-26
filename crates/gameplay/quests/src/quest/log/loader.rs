//! Compose QUEST-CONTENT-2 journals against the existing admitted state catalogue.
//! Unsupported source bindings are recorded explicitly, never approximated.

use serde::Deserialize;

use super::super::loader::LoweredQuestState;
use super::journal_source::{Journal, track};
use super::source_texts::SourceTexts;

#[path = "entry_journals.rs"]
mod entry_journals;
use super::{
    QuestJournal, QuestLogCatalogue, QuestLogContent, QuestLogKind, QuestLogMission, QuestLogQuest,
};

const QUESTS: &str = include_str!(
    "../../../../../../tools/content-schema/quest-authoring/samples/questlog/quests.json"
);
const TEXTS: &str = include_str!(
    "../../../../../../tools/content-schema/quest-authoring/samples/source_texts/source_texts.json"
);

/// CP 2026-10-22: content without an admitted track/ordered binding is excluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestLogExclusion {
    pub quest: String,
    pub mission: Option<String>,
    pub reason: &'static str,
}

/// Runtime content plus the fact-only boot audit of excluded source entries.
pub struct LoadedQuestLog {
    pub content: QuestLogContent,
    pub exclusions: Vec<QuestLogExclusion>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    quests: Vec<Quest>,
}

#[derive(Deserialize)]
struct Quest {
    identity: Identity,
    display_name: String,
    kind: String,
    shown_in_quest_log: bool,
    start: Option<Start>,
    #[serde(default)]
    hide_when_completed: bool,
    #[serde(default)]
    missions: Vec<Mission>,
}

#[derive(Deserialize)]
struct Identity {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    progress: String,
    at_least: i64,
}

#[derive(Deserialize)]
struct Mission {
    key: String,
    name: String,
    progress: String,
    start_value: i64,
    end_value: i64,
    journal: Journal,
}

/// Load the merged journal sources without adding tracks, writers or content pins.
pub fn load_embedded_quest_log(lowered: &LoweredQuestState) -> Result<LoadedQuestLog, String> {
    parse(QUESTS, TEXTS, crate::r4_entries::R4_JOURNALS, lowered)
}

fn parse(
    quests: &str,
    texts: &str,
    journals: &[(&str, &str)],
    lowered: &LoweredQuestState,
) -> Result<LoadedQuestLog, String> {
    let data = super::PROJECTIONS.as_ref().map_err(Clone::clone)?;
    let document: Document = serde_json::from_str(quests).map_err(|e| e.to_string())?;
    let texts = SourceTexts::parse(texts)?;
    let mut entries = Vec::new();
    let mut exclusions = Vec::new();
    for quest in document.quests {
        let source = quest
            .identity
            .key
            .split_once(":quest/")
            .map(|(_, key)| key)
            .ok_or("foreign journal quest")?;
        let key = format!("{}{source}", data.quest_prefix);
        let kind = match quest.kind.as_str() {
            "storyline" => QuestLogKind::Storyline,
            "reward_only" => QuestLogKind::RewardOnly,
            "script_only" => QuestLogKind::ScriptOnly,
            _ => return Err("unknown journal quest kind".into()),
        };
        let start = if key == super::super::grizzly_adams::QUEST {
            // The generic source export left this quest's start unbound. Crystal
            // grizzly_adams.lua:412-416 explicitly opens QuestLogEntry at zero on join.
            Some((
                super::super::grizzly_adams::storage_track(
                    super::super::grizzly_adams::QUEST_LOG_STORAGE,
                ),
                data.grizzly_start,
            ))
        } else {
            quest
                .start
                .as_ref()
                .and_then(|start| track(lowered, &start.progress).map(|key| (key, start.at_least)))
        };
        if lowered.catalogue().definition_hash(&key).is_none()
            || (quest.start.is_some() && start.is_none())
        {
            exclusions.push(QuestLogExclusion {
                quest: key,
                mission: None,
                reason: "no admitted progress track",
            });
            continue;
        }
        let mut missions = Vec::new();
        for mission in quest.missions {
            if key == super::super::grizzly_adams::QUEST
                && let Some(native) = super::super::grizzly_adams::journal(
                    &mission.name,
                    &mission.progress,
                    mission.start_value,
                    mission.end_value,
                )
            {
                missions.push(native);
                continue;
            }
            // The donor labels this line as the second addon and gives it
            // Atrad's 1–2 text, but points it at Vescu's 1–9 potion track.
            let mission_progress = if key == data.addon_quest && mission.key == data.addon_mission {
                &data.addon_progress
            } else {
                &mission.progress
            };
            let binding = track(lowered, mission_progress);
            let journal = mission.journal.lower(lowered, &texts)?;
            let (Some(track), Some(journal)) = (binding, journal) else {
                exclusions.push(QuestLogExclusion {
                    quest: key.clone(),
                    mission: Some(mission.key),
                    reason: "no admitted progress track",
                });
                continue;
            };
            missions.push(QuestLogMission {
                name: mission.name,
                track,
                start_value: mission.start_value,
                end_value: mission.end_value,
                journal,
            });
        }
        entries.push(QuestLogQuest {
            title: quest.display_name,
            key,
            kind,
            shown_in_quest_log: quest.shown_in_quest_log,
            start,
            hide_when_completed: quest.hide_when_completed,
            missions,
        });
    }
    super::super::world_change_journals::append_journals(&mut entries)?;
    append_chest_journals(lowered.catalogue(), &mut entries)?;
    let journal = measuring_tibia_journal()?;
    if lowered
        .catalogue()
        .track(&journal.missions[0].track)
        .is_some()
    {
        entries.push(journal);
    }
    let rules =
        entry_journals::append(journals, lowered.catalogue(), &mut entries, &mut exclusions)?;
    let catalogue = QuestLogCatalogue::with_rules(lowered.catalogue(), entries, rules)
        .map_err(|e| format!("journal catalogue: {e:?}"))?;
    Ok(LoadedQuestLog {
        content: QuestLogContent::new(catalogue, Vec::new()),
        exclusions,
    })
}

fn measuring_tibia_journal() -> Result<QuestLogQuest, String> {
    use super::JournalText;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SurveyJournal {
        quest: String,
        title: String,
        track: String,
        stages: [String; 4],
    }
    let source: SurveyJournal = serde_json::from_str(include_str!(
        "../../../../../../content/quests/missions/measuring-tibia-journal.json"
    ))
    .map_err(|error| error.to_string())?;
    Ok(QuestLogQuest {
        key: source.quest,
        title: source.title,
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((source.track.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Charos's Surveys".into(),
            track: source.track,
            start_value: 1,
            end_value: 4,
            journal: QuestJournal::PerStage(
                (1..=4).zip(source.stages.map(JournalText::Text)).collect(),
            ),
        }],
    })
}

#[cfg(test)]
#[path = "loader_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "cartography_tests.rs"]
mod cartography_tests;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChestJourney {
    quest: String,
    title: String,
    missions: Vec<ChestMission>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChestMission {
    name: String,
    track: String,
    goal: i64,
    text: String,
}

fn append_chest_journals(
    state: &super::super::QuestStateCatalogue,
    entries: &mut Vec<QuestLogQuest>,
) -> Result<(), String> {
    let journeys: Vec<ChestJourney> = serde_json::from_str(include_str!(
        "../../../../../../content/quests/chest-journey-journals.json"
    ))
    .map_err(|error| error.to_string())?;
    let mut registered = std::collections::BTreeSet::new();
    for journey in journeys {
        if !registered.insert(journey.quest.clone())
            || journey.missions.iter().any(|mission| mission.goal < 1)
        {
            return Err("duplicate chest journey or invalid mission goal".into());
        }
        let start = journey
            .missions
            .first()
            .ok_or("chest journey has no entry mission")?
            .track
            .clone();
        if journey.missions.iter().any(|mission| {
            state.track(&mission.track).is_none()
                && state
                    .completion_tracks(&journey.quest)
                    .any(|track| track == mission.track)
        }) {
            continue;
        }
        entries.retain(|entry| entry.key != journey.quest);
        entries.push(QuestLogQuest {
            key: journey.quest,
            title: journey.title,
            kind: QuestLogKind::Storyline,
            start: Some((start, 1)),
            shown_in_quest_log: true,
            hide_when_completed: false,
            missions: journey
                .missions
                .into_iter()
                .map(|mission| QuestLogMission {
                    name: mission.name,
                    track: mission.track,
                    start_value: 1,
                    end_value: mission.goal,
                    journal: QuestJournal::Fixed(super::JournalText::Text(mission.text)),
                })
                .collect(),
        });
    }
    Ok(())
}
