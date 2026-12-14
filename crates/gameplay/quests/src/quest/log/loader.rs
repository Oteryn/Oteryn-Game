//! Compose QUEST-CONTENT-2 journals against the existing admitted state catalogue.
//! Unsupported source bindings are recorded explicitly, never approximated.

use serde::Deserialize;

use super::super::loader::LoweredQuestState;
use super::journal_source::{Journal, track};
use super::source_texts::SourceTexts;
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
    parse(QUESTS, TEXTS, lowered)
}

fn parse(quests: &str, texts: &str, lowered: &LoweredQuestState) -> Result<LoadedQuestLog, String> {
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
        let key = format!("oteryn:quest.{source}");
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
            let binding = track(lowered, &mission.progress);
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
    if let Some(journal) = child_of_destiny_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    entries.retain(|entry| entry.key != super::super::monk_shrines::QUEST);
    entries.push(super::super::monk_shrines::journal());
    if let Some(journal) = drift_watch_journal(lowered) {
        entries.push(journal);
    }
    entries.retain(|entry| entry.key != super::super::kill_objectives::QUEST);
    entries.push(super::super::kill_objectives::journal());
    if let Some(journal) = blind_the_enemy_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    let costume_journal = super::super::hive_access::costume_journal();
    if lowered
        .catalogue()
        .definition_hash(&costume_journal.key)
        .is_some()
    {
        entries.retain(|entry| entry.key != costume_journal.key);
        entries.push(costume_journal);
    }
    entries.extend(courtyard_sightline_journal(lowered));
    if let Some(journal) = make_believe_journal(lowered) {
        entries.push(journal);
    }
    if let Some(journal) = lantern_standard_journal(lowered) {
        entries.push(journal);
    }
    if let Some(journal) = quarry_survey_journal(lowered) {
        entries.push(journal);
    }
    entries.extend(windward_survey_journal(lowered));
    let carried = super::super::carried_demand::journal();
    entries.retain(|entry| entry.key != carried.key);
    entries.push(carried);
    if let Some(journal) =
        super::super::world_callbacks::event_minigames::orcsoberfest_journal(lowered.catalogue())
    {
        entries.push(journal);
    }
    super::super::world_change_journals::append_journals(&mut entries)?;
    super::civic::append(&mut entries)?;
    if let Some(journal) = royal_bounacean_journal(lowered) {
        entries.push(journal);
    }
    let journal = measuring_tibia_journal()?;
    if lowered
        .catalogue()
        .track(&journal.missions[0].track)
        .is_some()
    {
        entries.push(journal);
    }
    let catalogue = QuestLogCatalogue::new(lowered.catalogue(), entries)
        .map_err(|e| format!("journal catalogue: {e:?}"))?;
    Ok(LoadedQuestLog {
        content: QuestLogContent::new(catalogue, Vec::new()),
        exclusions,
    })
}

fn child_of_destiny_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;

    let key = "oteryn:quest.authored.child_of_destiny_quest";
    let phase = "oteryn:quest-progress/engenc/child/phase";
    lowered.catalogue().track(phase)?;
    Some(QuestLogQuest {
        key: key.into(),
        title: "Child of Destiny Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((phase.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Combat Training".into(),
            track: phase.into(),
            start_value: 1,
            end_value: 6,
            journal: QuestJournal::PerStage(
                [
                    (1, "Defeat a Party Skeleton to finish Neill's first lesson."),
                    (2, "Hit a Party Skeleton with a Mean Paladin Spear."),
                    (
                        3,
                        "Hit a Party Skeleton with a Lightest Magic Missile Rune.",
                    ),
                    (4, "Speak to Salbra about training."),
                    (5, "Speak to the Destiny Seer about the festival."),
                    (
                        6,
                        "You completed your training and received the Seer's provisions.",
                    ),
                ]
                .into_iter()
                .map(|(value, text)| (value, JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn lantern_standard_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/lantern-standard/stage")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "The Lantern Standard".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Clear the signal yard".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (
                        1,
                        "Inspect the yard four paces west and one south of Zella.",
                    ),
                    (2, "The yard is clear. Return to Zella and say report."),
                    (3, "Zella signed the signal book for the next watch."),
                ]
                .into_iter()
                .map(|(value, text)| (value, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn quarry_survey_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/quarry-survey/stage")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Quarry Survey".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Inspect the quarry floor".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (
                        1,
                        "Enter the quarry below the Warrens and inspect the floor.",
                    ),
                    (
                        2,
                        "Report the fresh spoil to Neris Vale. Say quarry report.",
                    ),
                    (3, "Neris logged the fresh spoil in the survey ledger."),
                ]
                .into_iter()
                .map(|(value, text)| (value, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn windward_survey_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/windward-survey/stage")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Windward Survey".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Check the survey room floor".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (1, "Enter the Windward Survey Room and check the floor one pace north of the entrance."),
                    (2, "Use the north wall to return and say windward report to Onfroi during the day."),
                    (3, "Onfroi logged the floor check in the survey ledger."),
                ]
                .into_iter()
                .map(|(value, text)| (value, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn courtyard_sightline_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/courtyard-sightline/stage")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "A Line in the Paving".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Read the mason's marks".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 2,
            journal: QuestJournal::PerStage([
                (1, super::JournalText::Text("Follow the mark three paces south and inspect the northeast corner of the sundial.".into())),
                (2, super::JournalText::Text("I found the second notch on the rim. The paving preserves the line the masons used to set the dial.".into())),
            ].into()),
        }],
    })
}

fn make_believe_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;

    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/make-believe/story")?;
    // Keep the journal open and show the hold for any saved opening stage.
    let end_value = track.max.checked_add(1)?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Make Believe".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Passage to Thalassara".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value,
            journal: QuestJournal::PerStage(
                [
                    (
                        1,
                        "Ask Wayland about infiltration to hear the Venore storehouse briefing.",
                    ),
                    (
                        2,
                        "Wayland has briefed you. Passage to Thalassara is currently unavailable.",
                    ),
                    (3, "Passage to Thalassara is currently unavailable."),
                ]
                .into_iter()
                .map(|(value, text)| (value, JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn drift_watch_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = lowered
        .catalogue()
        .track("oteryn:quest-progress/drift-watch/phase")?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Drift Watch".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.key.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Watch the rat trail".into(),
            track: track.key.clone(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(
                [
                    (1, "Use Neris Vale's wooden whistle on a live rat south of her post."),
                    (2, "The rat turned toward the bank. Return to Neris Vale and say survey report."),
                    (3, "Neris Vale recorded your observation and paid you 12 gold."),
                ]
                .into_iter()
                .map(|(value, text)| (value, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

fn royal_bounacean_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;
    let track = "oteryn:quest-progress/royal-bounacean-advisor/stage";
    let quest = &lowered.catalogue().track(track)?.quest;
    let stages = [
        "Report your victory over Megasylvan Yselda to Kesar the Younger.",
        "Defeat Megasylvan Yselda again and keep all four Megasylvan Saplings alive.",
        "Tell John the Carpenter about Yselda at night to claim the first addon.",
        "Finish the Order of the Stag and ask Kesar about your role as advisor.",
        "You earned both addons for the Royal Bounacean Advisor outfit.",
    ];
    Some(QuestLogQuest {
        key: quest.clone(),
        title: "Royal Bounacean Advisor Outfits Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Royal Bounacean Advisor".into(),
            track: track.into(),
            start_value: 1,
            end_value: 5,
            journal: QuestJournal::PerStage(
                (1..)
                    .zip(stages)
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
            ),
        }],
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

fn blind_the_enemy_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;
    let key = "oteryn:quest.to_blind_the_enemy_quest";
    let mission = "oteryn:quest-progress/to-blind-the-enemy/mission";
    lowered.catalogue().track(mission)?;
    Some(QuestLogQuest {
        key: key.into(),
        title: "To Blind the Enemy Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((mission.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "To Blind the Enemy".into(),
            track: mission.into(),
            start_value: 1,
            end_value: 4,
            journal: QuestJournal::PerStage(
                [
                    (
                        1,
                        "Take Eroth's mirror to the top of Elvenbane's central tower.",
                    ),
                    (2, "Use the mirror on the scrying ball."),
                    (
                        3,
                        "Recover the four tower treasures and report back to Eroth.",
                    ),
                    (4, "You blinded the enemy and received Eroth's reward."),
                ]
                .into_iter()
                .map(|(value, text)| (value, JournalText::Text(text.into())))
                .collect(),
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
