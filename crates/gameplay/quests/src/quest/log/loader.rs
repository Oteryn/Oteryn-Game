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
    let mut sea_serpent_missions = Vec::new();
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
    entries.retain(|entry| entry.key != super::super::lightbearer::QUEST);
    entries.push(super::super::lightbearer::journal());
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
    append_classic_journals(lowered, &mut entries);
    super::venore_daily::append_journal(lowered.catalogue(), &mut entries);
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
    if let Some(journal) = nomads_camp_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    if let Some(journal) = cartography_journal(lowered)? {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    super::super::world_change_journals::append_journals(&mut entries)?;
    expeditions::append(lowered.catalogue(), &mut entries);
    for journal in super::playable_journals::entries() {
        if let Some(entry) = entries.iter_mut().find(|entry| entry.key == journal.key) {
            *entry = journal;
        }
    }
    if let Some(journal) = podzilla_journal(lowered) {
        entries.retain(|entry| entry.key != journal.key);
        entries.push(journal);
    }
    apply_assignment_journals(lowered, &mut entries);
    if lowered
        .catalogue()
        .track(super::super::fire_feathered_native::PERSONAL_COMPLETION)
        .is_some()
    {
        entries.push(super::super::fire_feathered_native::journal());
    }
    super::civic::append(&mut entries)?;
    let catalogue = QuestLogCatalogue::new(lowered.catalogue(), entries)
        .map_err(|e| format!("journal catalogue: {e:?}"))?;
    Ok(LoadedQuestLog {
        content: QuestLogContent::new(catalogue, Vec::new()),
        exclusions,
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

fn append_classic_journals(lowered: &LoweredQuestState, entries: &mut Vec<QuestLogQuest>) {
    for (key, title, start, missions) in [
        (
            "oteryn:quest.berserker_treasure_quest",
            "Berserker Treasure Quest",
            "oteryn:quest-progress/chosen-source/berserker_treasure_quest/s1",
            &[(
                "Orc Berserkers",
                "oteryn:quest-progress/berserker-treasure/kills",
                0,
                6,
                "Defeat six Orc Berserkers on the treasure floor and search the chest.",
                "You defeated six Orc Berserkers. Search the treasure chest.",
            )][..],
        ),
        (
            "oteryn:quest.black_knight_quest",
            "Black Knight Quest",
            "oteryn:quest-progress/m01c-black-knight-route",
            &[
                (
                    "Black Knight Villa",
                    "oteryn:quest-progress/m01c-black-knight-route",
                    1,
                    2,
                    "Use Key 5010 to open the door to the Black Knight Villa.",
                    "You opened the Villa. Find the Black Knight below it.",
                ),
                (
                    "Black Knight",
                    "oteryn:quest-progress/black-knight/kills",
                    0,
                    1,
                    "Defeat the Black Knight in his chamber.",
                    "You defeated the Black Knight. Claim the Crown Armor and Crown Shield.",
                ),
            ][..],
        ),
        (
            "oteryn:quest.hidden_threats_quest",
            "Hidden Threats Quest",
            "oteryn:quest-progress/questpc7/hidden/programme",
            &[(
                "Concealed Corym Chamber",
                "oteryn:quest-progress/questpc7/hidden/kills",
                0,
                5,
                "Defeat five Coryms in the concealed chamber.",
                "You defeated five Coryms. Search the cache for valuables.",
            )][..],
        ),
    ] {
        if lowered.catalogue().track(start).is_none()
            || missions
                .iter()
                .any(|(_, track, _, _, _, _)| lowered.catalogue().track(track).is_none())
        {
            continue;
        }
        entries.retain(|entry| entry.key != key);
        let missions = missions
            .iter()
            .map(|&(name, track, start_value, end_value, active, done)| {
                let mut stages = (start_value..end_value)
                    .map(|value| (value, JournalText::Text(active.into())))
                    .collect::<std::collections::BTreeMap<_, _>>();
                stages.insert(end_value, JournalText::Text(done.into()));
                QuestLogMission {
                    name: name.into(),
                    track: track.into(),
                    start_value,
                    end_value,
                    journal: QuestJournal::PerStage(stages),
                }
            })
            .collect();
        entries.push(QuestLogQuest {
            key: key.into(),
            title: title.into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((start.into(), 1)),
            hide_when_completed: false,
            missions,
        });
    }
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

fn cartography_journal(lowered: &LoweredQuestState) -> Result<Option<QuestLogQuest>, String> {
    use super::super::world_callbacks;
    use super::{JournalPiece, JournalText};
    const QUEST: &str = "oteryn:quest.authored.cartography_101_quest";
    const ASSIGNMENT: &str = "oteryn:quest-progress/cartography-101/assignment";
    const COUNT: &str = "oteryn:quest-progress/cartography-101/surveyed";
    let Some(count) = lowered.catalogue().track(COUNT) else {
        return Ok(None);
    };
    let mut missions = vec![QuestLogMission {
        name: "Guild survey".into(),
        track: ASSIGNMENT.into(),
        start_value: 1,
        end_value: 2,
        journal: QuestJournal::PerStage(
            [
                (
                    1,
                    JournalText::Template(vec![
                        JournalPiece::Text(
                            "Use your map near the listed landmarks. Survey progress: ".into(),
                        ),
                        JournalPiece::Percentage {
                            track: COUNT.into(),
                            total: count.max,
                        },
                        JournalPiece::Text(". Show the completed survey to Rotem Valos.".into()),
                    ]),
                ),
                (
                    2,
                    JournalText::Text("Rotem Valos accepted your completed survey.".into()),
                ),
            ]
            .into_iter()
            .collect(),
        ),
    }];
    for callback in world_callbacks::embedded_callbacks()?
        .iter()
        .filter(|c| c.quest == QUEST)
    {
        let name = callback
            .key
            .rsplit('/')
            .next()
            .ok_or("Cartography landmark name")?;
        let track = format!("oteryn:quest-progress/cartography-101/{name}");
        let at = callback
            .selector
            .position
            .ok_or("Cartography landmark position")?;
        missions.push(QuestLogMission {
            name: name.replace('-', " "),
            track,
            start_value: 0,
            end_value: 1,
            journal: QuestJournal::PerStage(
                [
                    (
                        0,
                        JournalText::Text(format!(
                            "Use your map near ({}, {}, floor {}).",
                            at.x, at.y, -at.floor
                        )),
                    ),
                    (1, JournalText::Text("Charted.".into())),
                ]
                .into_iter()
                .collect(),
            ),
        });
    }
    Ok(Some(QuestLogQuest {
        key: QUEST.into(),
        title: "Cartography 101 Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((ASSIGNMENT.into(), 1)),
        hide_when_completed: false,
        missions,
    }))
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

fn nomads_camp_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let track = "oteryn:quest-progress/nomads_mini/stage";
    lowered.catalogue().track(track)?;
    let title = "Nomads Mini World Change";
    Some(QuestLogQuest {
        key: "oteryn:quest.authored.nomads_mini_world_change".into(),
        title: title.into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((track.into(), 0)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Nomad Supply Caches".into(),
            track: track.into(),
            start_value: 0,
            end_value: 5,
            journal: QuestJournal::PerStage(
                [
                    (
                        0,
                        "Open the ham cache at the camp northeast of Ancient Ruins Tomb.",
                    ),
                    (
                        1,
                        "Find the camp northeast of Shadow Tomb when it is active.",
                    ),
                    (
                        2,
                        "Open the fish cache at the camp northeast of Shadow Tomb.",
                    ),
                    (
                        3,
                        "Find the camp south of Ancient Ruins Tomb when it is active.",
                    ),
                    (
                        4,
                        "Open the fur bag cache at the camp south of Ancient Ruins Tomb.",
                    ),
                    (5, "You recovered supplies from all three Nomad camps."),
                ]
                .into_iter()
                .map(|(stage, text)| (stage, super::JournalText::Text(text.into())))
                .collect(),
            ),
        }],
    })
}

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
fn podzilla_journal(lowered: &LoweredQuestState) -> Option<QuestLogQuest> {
    let mission = super::super::podzilla::TRACK;
    lowered.catalogue().track(mission)?;
    Some(QuestLogQuest {
        key: super::super::podzilla::QUEST.into(),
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
