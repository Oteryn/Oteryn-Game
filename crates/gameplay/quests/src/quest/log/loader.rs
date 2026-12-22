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

const APE_CITY: &str = "oteryn:quest.the_ape_city_quest";
const APE_CITY_STAGE: &str = "oteryn:quest-progress/chosen/ape-city/stage";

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
    let document: Document = serde_json::from_str(quests).map_err(|e| e.to_string())?;
    let texts = SourceTexts::parse(texts)?;
    let mut entries = Vec::new();
    let mut exclusions = Vec::new();
    let mut sea_serpent_missions = Vec::new();
    let playable = super::playable_journals::entries();
    for quest in document.quests {
        let source = quest
            .identity
            .key
            .split_once(":quest/")
            .map(|(_, key)| key)
            .ok_or("foreign journal quest")?;
        let key = format!("oteryn:quest.{source}");
        if let Some(journal) = playable.iter().find(|journal| journal.key == key) {
            entries.push(journal.clone());
            continue;
        }
        if key == super::super::crystal_warlord::QUEST
            && lowered.catalogue().definition_hash(&key).is_some()
        {
            entries.push(super::super::crystal_warlord::journal());
            continue;
        }
        let kind = match quest.kind.as_str() {
            "storyline" => QuestLogKind::Storyline,
            "reward_only" => QuestLogKind::RewardOnly,
            "script_only" => QuestLogKind::ScriptOnly,
            _ => return Err("unknown journal quest kind".into()),
        };
        let ape_city_stage = key == APE_CITY
            && lowered
                .catalogue()
                .track(APE_CITY_STAGE)
                .is_some_and(|track| track.quest == key && track.min == 0 && track.max == 15);
        let start = if ape_city_stage {
            Some((APE_CITY_STAGE.into(), 1))
        } else if key == super::super::grizzly_adams::QUEST {
            // The generic source export left this quest's start unbound. Crystal
            // grizzly_adams.lua:412-416 explicitly opens QuestLogEntry at zero on join.
            Some((
                super::super::grizzly_adams::storage_track(
                    super::super::grizzly_adams::QUEST_LOG_STORAGE,
                ),
                0,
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
            if ape_city_stage && mission.key == "hairycles_missions" {
                missions.push(ape_city_mission(mission.name));
                continue;
            }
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
            if key == "oteryn:quest.tibia_tales"
                && let Some(source_track) = mission
                    .progress
                    .strip_prefix("canary:quest-progress/quest/u8_2/the_hunt_for_the_sea_serpent/")
            {
                let track = match source_track {
                    "fish_for_aserpent" => Some(super::super::sea_serpent::FISH),
                    "quest_line" => Some(super::super::sea_serpent::TRACKS[0]),
                    _ => None,
                };
                if let Some(track) = track
                    && lowered.catalogue().track(track).is_some()
                    && let Some(journal) = mission.journal.lower(lowered, &texts)?
                {
                    sea_serpent_missions.push(QuestLogMission {
                        name: mission.name,
                        track: track.into(),
                        start_value: mission.start_value,
                        end_value: mission.end_value,
                        journal,
                    });
                    continue;
                }
            }
            // The donor labels this line as the second addon and gives it
            // Atrad's 1–2 text, but points it at Vescu's 1–9 potion track.
            let mission_progress = match (key.as_str(), mission.key.as_str()) {
                ("oteryn:quest.outfit_and_addon_quests", "assassin_addon_the_red_death") => {
                    "canary:quest-progress/quest/u7_8/assassin_outfits/assassin_second_addon"
                }
                _ => &mission.progress,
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
        if key == "oteryn:quest.no_rest_for_the_wicked_quest"
            && let Some(mission) = native_mission(
                lowered,
                &key,
                "Evil to the Core",
                "oteryn:quest-progress/crystalserver/quest/u14_10/no_rest_for_the_wicked/lai/initial_essences",
                &[
                    (
                        0,
                        "Speak to Lai at Azzilon Castle and bring her 100 Demonic Core Essences.",
                    ),
                    (1, "You delivered 100 Demonic Core Essences to Lai."),
                ],
            )
        {
            missions.insert(0, mission);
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
    if !sea_serpent_missions.is_empty() {
        let key = super::super::sea_serpent::QUEST;
        entries.retain(|entry| entry.key != key);
        exclusions.retain(|entry| entry.quest != key);
        entries.push(QuestLogQuest {
            key: key.into(),
            title: "The Hunt for the Sea Serpent".into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((super::super::sea_serpent::FISH.into(), 1)),
            hide_when_completed: false,
            missions: sea_serpent_missions,
        });
    }
    entries.retain(|entry| entry.key != super::super::monk_shrines::QUEST);
    entries.push(super::super::monk_shrines::journal());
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
    entry_journals::append(journals, lowered.catalogue(), &mut entries)?;
    let catalogue = QuestLogCatalogue::new(lowered.catalogue(), entries)
        .map_err(|e| format!("journal catalogue: {e:?}"))?;
    Ok(LoadedQuestLog {
        content: QuestLogContent::new(catalogue, Vec::new()),
        exclusions,
    })
}

fn native_mission(
    lowered: &LoweredQuestState,
    quest: &str,
    name: &str,
    track: &str,
    stages: &[(i64, &str)],
) -> Option<QuestLogMission> {
    let declaration = lowered.catalogue().track(track)?;
    let end_value = stages.last()?.0;
    if declaration.quest != quest || declaration.max < end_value {
        return None;
    }
    Some(QuestLogMission {
        name: name.into(),
        track: track.into(),
        start_value: stages.first()?.0,
        end_value,
        journal: QuestJournal::PerStage(
            stages
                .iter()
                .map(|(value, text)| (*value, super::JournalText::Text((*text).into())))
                .collect(),
        ),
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

fn ape_city_mission(name: String) -> QuestLogMission {
    use super::{JournalText, QuestJournal};

    // The playable route uses its own stage numbers and tasks. In particular,
    // Hairycles asks for a banana and parchment where the donor journal describes
    // alternate tasks, so these entries describe the stages that actually commit.
    let entries = [
        (1, "Find a banana for Hairycles."),
        (2, "Bring the banana to Hairycles."),
        (3, "Ask Hairycles for your next mission."),
        (4, "Recover the old parchment for Hairycles."),
        (5, "Bring the parchment to Hairycles."),
        (6, "Decipher the signs for Hairycles."),
        (7, "Recover a hair from the holy ape."),
        (8, "Bring the holy ape hair to Hairycles."),
        (9, "Ask Hairycles about the catacombs."),
        (10, "Take the Snake Destroyer into Banuta."),
        (
            11,
            "Use the Snake Destroyer on the amphorae and enter the deeper catacombs.",
        ),
        (12, "Set the six levers and open the catacombs gate."),
        (13, "Destroy the snake statue beyond the gate."),
        (14, "Report back to Hairycles."),
        (
            15,
            "You completed Hairycles' missions and earned the shaman outfit.",
        ),
    ];
    QuestLogMission {
        name,
        track: APE_CITY_STAGE.into(),
        start_value: 1,
        end_value: 15,
        journal: QuestJournal::PerStage(
            entries
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
        ),
    }
}

#[cfg(test)]
#[path = "loader_tests.rs"]
mod tests;

#[cfg(test)]
#[test]
fn cartography_survey_counts_each_landmark_once_and_requires_full_report() -> Result<(), String> {
    use std::collections::BTreeMap;
    const QUEST: &str = "oteryn:quest.authored.cartography_101_quest";
    const COUNT: &str = "oteryn:quest-progress/cartography-101/surveyed";
    let lowered = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let rewards = super::super::reward_callbacks::offered_for(catalogue)?;
    let assignment = rewards
        .iter()
        .find(|c| c.quest == QUEST && c.key.ends_with("/assign"))
        .ok_or("Rotem assignment")?;
    let report = rewards
        .iter()
        .find(|c| c.quest == QUEST && c.completes)
        .ok_or("Rotem report")?;
    let transition = |key| {
        catalogue
            .transition(key)
            .ok_or_else(|| format!("missing {key}"))
    };
    let finish = transition(&report.key)?;
    let mut tracks = BTreeMap::new();
    let callbacks = super::super::world_callbacks::load()?;
    let landmarks: Vec<_> = callbacks.iter().filter(|c| c.quest == QUEST).collect();
    let count = catalogue.track(COUNT).ok_or("surveyed track")?;
    assert_eq!(
        landmarks.len(),
        usize::try_from(count.max).map_err(|e| e.to_string())?
    );
    assert_eq!(
        report.achievement.as_deref(),
        Some("oteryn:achievement/cartography_101")
    );
    assert!(
        catalogue
            .evaluate(transition(&landmarks[0].key)?, &tracks, 0)
            .is_err()
    );
    for change in catalogue
        .evaluate(transition(&assignment.key)?, &tracks, 0)
        .map_err(|e| format!("assignment: {e:?}"))?
    {
        tracks.insert(change.track, change.after);
    }
    struct Facts<'a>(&'a BTreeMap<String, i64>);
    impl super::QuestLogFacts for Facts<'_> {
        fn track_value(&self, key: &str) -> Option<i64> {
            self.0.get(key).copied()
        }
        fn quest_state(&self, quest: &str) -> Option<super::QuestLogState<'_>> {
            (quest == QUEST).then_some(super::QuestLogState {
                pinned_content_revision: "content-1",
                completed: false,
            })
        }
    }
    let log = load_embedded_quest_log(&lowered)?;
    let index = log
        .content
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST)
        .ok_or("Cartography journal")?;
    let index = u32::try_from(index).map_err(|e| e.to_string())?;
    let percent = |tracks: &BTreeMap<String, i64>, expected| {
        log.content.line(&Facts(tracks), index).is_some_and(|line| {
            line.missions[0]
                .text
                .contains(&format!("progress: {expected}%."))
        })
    };
    assert!(percent(&tracks, 0));
    for (index, callback) in landmarks.iter().rev().enumerate() {
        assert!(catalogue.evaluate(finish, &tracks, 0).is_err());
        let rule = transition(&callback.key)?;
        assert!(
            callback
                .item_on_target
                .as_ref()
                .is_some_and(|tool| tool.selected_instance && tool.reusable)
        );
        let [minimum, maximum] = callback
            .effects
            .direct_use_area
            .ok_or("Cartography survey area")?;
        let anchor = callback
            .selector
            .position
            .ok_or("Cartography landmark position")?;
        assert!(callback.admits_direct_use(anchor));
        assert!(callback.admits_direct_use(minimum) && callback.admits_direct_use(maximum));
        assert!(
            !callback.admits_direct_use(super::super::world_callbacks::Position {
                x: maximum.x + 1,
                ..maximum
            })
        );
        for change in catalogue
            .evaluate(rule, &tracks, 0)
            .map_err(|e| format!("survey: {e:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        if index == landmarks.len() / 2 - 1 {
            assert!(percent(&tracks, 50));
        }
        assert!(catalogue.evaluate(rule, &tracks, 0).is_err());
    }
    assert_eq!(tracks.get(COUNT), Some(&count.max));
    assert!(catalogue.evaluate(finish, &tracks, 0).is_ok());
    assert!(percent(&tracks, 100));
    Ok(())
}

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
