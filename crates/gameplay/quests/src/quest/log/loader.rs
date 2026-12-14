//! Compose QUEST-CONTENT-2 journals against the existing admitted state catalogue.
//! Unsupported source bindings are recorded explicitly, never approximated.

use serde::Deserialize;
#[path = "expeditions.rs"]
mod expeditions;

use super::super::loader::LoweredQuestState;
use super::journal_source::{Journal, track};
use super::source_texts::SourceTexts;
use super::{
    JournalText, QuestJournal, QuestLogCatalogue, QuestLogContent, QuestLogKind, QuestLogMission,
    QuestLogQuest,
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
        if key == "oteryn:quest.nightmare_isles_mini_world_change" {
            if let Some(entry) = nightmare_isles_journal(lowered, &key, &quest.display_name) {
                entries.push(entry);
                continue;
            }
        }
        if let Some(mission) = native_single_mission(lowered, &key) {
            entries.push(QuestLogQuest {
                title: quest.display_name,
                key,
                kind: QuestLogKind::Storyline,
                shown_in_quest_log: true,
                start: Some((mission.track.clone(), mission.start_value)),
                hide_when_completed: false,
                missions: vec![mission],
            });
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
        if (lowered.catalogue().definition_hash(&key).is_none()
            && !super::playable_journals::projects_existing_warmaster(lowered.catalogue(), &key))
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
            let (Some(track), Some(mut journal)) = (binding, journal) else {
                exclusions.push(QuestLogExclusion {
                    quest: key.clone(),
                    mission: Some(mission.key),
                    reason: "no admitted progress track",
                });
                continue;
            };
            let mut start_value = mission.start_value;
            if track == "oteryn:quest-progress/quest/u8_1/tibia_tales/aritos_task" {
                // The sealed cave blocks the peace negotiation. Keep the later
                // journal stages for characters who already reached them.
                start_value = 2;
                if let QuestJournal::PerStage(stages) = &mut journal {
                    stages.remove(&1);
                }
            }
            missions.push(QuestLogMission {
                name: mission.name,
                track,
                start_value,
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
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    for (quest, title, start, mission, track, first, stages) in [
        (
            "oteryn:quest.between_the_lines_quest",
            "Between the Lines Quest",
            "oteryn:quest-progress/quest/between_the_lines/phase",
            "Inkwing",
            "oteryn:quest-progress/quest/between_the_lines/inkwing",
            0,
            [
                "Follow the ink traces outside Carlin and defeat Inkwing.",
                "You defeated Inkwing.",
            ],
        ),
        (
            "oteryn:quest.feral_trappers_quest",
            "Feral Trappers Quest",
            "oteryn:quest-progress/m01c-feral-trappers-route",
            "Crocodile Hunt",
            "oteryn:quest-progress/m01c-feral-trappers-route",
            1,
            [
                "Defeat 25 crocodiles for the hunting programme.",
                "You completed the crocodile hunt.",
            ],
        ),
    ] {
        if lowered.catalogue().track(start).is_none() || lowered.catalogue().track(track).is_none()
        {
            continue;
        }
        let journal = QuestLogQuest {
            key: quest.into(),
            title: title.into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((start.into(), 1)),
            hide_when_completed: false,
            missions: vec![QuestLogMission {
                name: mission.into(),
                track: track.into(),
                start_value: first,
                end_value: first + 1,
                journal: QuestJournal::PerStage(
                    [
                        (first, super::JournalText::Text(stages[0].into())),
                        (first + 1, super::JournalText::Text(stages[1].into())),
                    ]
                    .into(),
                ),
            }],
        };
        entries.retain(|entry| entry.key != quest);
        entries.insert(
            entries.partition_point(|entry| entry.key.as_str() < quest),
            journal,
        );
    }
    for journal in [podzilla_journal(lowered), rathleton_journal(lowered)]
        .into_iter()
        .flatten()
    {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    let carried = super::super::carried_demand::journal();
    entries.retain(|entry| entry.key != carried.key);
    entries.push(carried);
    super::super::world_change_journals::append_journals(&mut entries)?;
    for journal in super::playable_journals::entries() {
        if let Some(entry) = entries.iter_mut().find(|entry| entry.key == journal.key) {
            *entry = journal;
        }
    }
    apply_assignment_journals(lowered, &mut entries);
    expeditions::append(lowered.catalogue(), &mut entries);
    let catalogue = QuestLogCatalogue::new(lowered.catalogue(), entries)
        .map_err(|e| format!("journal catalogue: {e:?}"))?;
    Ok(LoadedQuestLog {
        content: QuestLogContent::new(catalogue, Vec::new()),
        exclusions,
    })
}

fn podzilla_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let mission = "oteryn:quest-progress/podzilla/mission";
    lowered.catalogue().track(mission)?;
    Some(QuestLogQuest {
        key: "oteryn:quest.authored.podzilla_quest".into(),
        title: "Podzilla Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((mission.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "The Rise of Podzilla".into(),
            track: mission.into(),
            start_value: 1,
            end_value: 1,
            journal: QuestJournal::Fixed(super::JournalText::Text(
                "You accepted Gunther's mission. Speak to Captain Seahorse about Gunther at the Edron ship."
                    .into(),
            )),
        }],
    })
}

fn rathleton_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    use super::JournalText;
    let key = "oteryn:quest.authored.rathleton_quest";
    let rank = "oteryn:quest-progress/rathleton/rank";
    let spent = "oteryn:quest-progress/rathleton/votes-spent";
    lowered.catalogue().track(rank)?;
    lowered.catalogue().track(spent)?;
    Some(QuestLogQuest {
        key: key.into(),
        title: "Rathleton Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((spent.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Citizen Rank".into(),
            track: rank.into(),
            start_value: 0,
            end_value: 4,
            journal: QuestJournal::PerStage(
                [
                    (0, "Cast 50 votes and ask Marvin for promotion to Commoner."),
                    (
                        1,
                        "Cast 150 votes in total and ask Marvin for promotion to Inhabitant.",
                    ),
                    (
                        2,
                        "Cast 300 votes in total and ask Marvin for promotion to Citizen.",
                    ),
                    (
                        3,
                        "Cast 500 votes in total and ask Marvin for promotion to Squire.",
                    ),
                    (4, "Marvin promoted you to Rathleton Squire."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                .collect(),
            ),
        }],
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

fn nightmare_isles_journal(
    lowered: &LoweredQuestState,
    quest: &str,
    title: &str,
) -> Option<QuestLogQuest> {
    const PREFIX: &str = "oteryn:quest-progress/chosen-source/nightmare_isles_mini_world_change/";
    let start = format!("{PREFIX}visited");
    if lowered.catalogue().track(&start)?.quest != quest {
        return None;
    }
    let mut missions = Vec::new();
    for (name, stage) in [
        ("Nightmare River", "s1"),
        ("Nightmare Coast", "s2"),
        ("Nightmare in the Tar Pits", "s3"),
    ] {
        missions.push(native_mission(
            lowered,
            quest,
            name,
            &format!("{PREFIX}{stage}"),
            &[
                (-1, "Enter the Nightmare Isles when this entrance is open."),
                (1, "You explored this entrance to the Nightmare Isles."),
            ],
        )?);
    }
    let goal = super::super::native_kill_goals::load()
        .ok()?
        .iter()
        .find(|goal| goal.quest == quest)?;
    missions.push(QuestLogMission {
        name: "Creatures of the Nightmare Isles".into(),
        track: goal.counter.clone(),
        start_value: 0,
        end_value: i64::from(goal.count),
        journal: QuestJournal::Fixed(super::JournalText::Text(
            "Visit all three entrances, then read the diary page near the island landing. Defeat 20 creatures on the islands.".into(),
        )),
    });
    Some(QuestLogQuest {
        key: quest.into(),
        title: title.into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((start, 1)),
        hide_when_completed: false,
        missions,
    })
}

fn native_single_mission(lowered: &LoweredQuestState, quest: &str) -> Option<QuestLogMission> {
    let (name, track, stages): (_, _, &[(i64, &str)]) = match quest {
        "oteryn:quest.liquid_black_quest" => (
            "Visitor",
            super::super::liquid_black::VISITOR,
            &[
                (
                    1,
                    "Find the notes and coordinates in the cave at Gray Beach.",
                ),
                (2, "Use the chair beside the machine to find Spectulus."),
                (3, "Ask Spectulus about his machine."),
                (4, "Find the shortcut connecting Gray Beach and Fiehonja."),
                (
                    5,
                    "You unlocked the shortcut between Gray Beach and Fiehonja.",
                ),
            ],
        ),
        "oteryn:quest.machinery_of_war_quest" => (
            "War Plans",
            "oteryn:quest-progress/m07/machinery_of_war/war_plans",
            &[
                (1, "Study the blackboard in the Orc Fortress."),
                (2, "Report the orcs' plans to Baxter."),
                (3, "You reported the orcs' plans to Baxter."),
            ],
        ),
        _ => return None,
    };
    native_mission(lowered, quest, name, track, stages)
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

fn apply_assignment_journals(lowered: &LoweredQuestState, entries: &mut Vec<QuestLogQuest>) {
    let assignments = [
        (
            "oteryn:quest.authored.20_years_a_cook_quest",
            "oteryn:quest-progress/authored/20_years_a_cook_quest/s1",
            "20 Years a Cook",
            "Cheaty referred you to the Draccoon at the Venore dumpster.",
        ),
        (
            "oteryn:quest.authored.a_pirate_s_death_to_me",
            "oteryn:quest-progress/authored/a_pirate_s_death_to_me/s1",
            "A Pirate's Death to Me",
            "Smaralda marked your soul with the Torch.",
        ),
        (
            "oteryn:quest.authored.annual_autumn_vintage",
            "oteryn:quest-progress/authored/annual_autumn_vintage/s1",
            "Annual Autumn Vintage",
            "Emilie assigned you to help with the winterberry vintage.",
        ),
        (
            "oteryn:quest.within_the_tides_quest",
            "oteryn:quest-progress/chosen-source/within_the_tides_quest/s1",
            "Within the Tides",
            "Tarun asked you to investigate the Asuri palace.",
        ),
    ];
    entries.sort_unstable_by(|left, right| left.key.cmp(&right.key));
    for (quest, track, title, text) in assignments {
        if lowered.catalogue().track(track).is_none() {
            continue;
        }
        let assignment = QuestLogQuest {
            key: quest.into(),
            title: title.into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((track.into(), 1)),
            hide_when_completed: false,
            missions: vec![QuestLogMission {
                name: "Assignment".into(),
                track: track.into(),
                start_value: 1,
                end_value: 1,
                journal: QuestJournal::Fixed(JournalText::Text(text.into())),
            }],
        };
        match entries.binary_search_by(|entry| entry.key.as_str().cmp(quest)) {
            Ok(index) if entries[index].start.is_none() && entries[index].missions.is_empty() => {
                entries[index] = assignment;
            }
            Ok(_) => {}
            Err(index) => entries.insert(index, assignment),
        }
    }
}

fn blind_the_enemy_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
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
