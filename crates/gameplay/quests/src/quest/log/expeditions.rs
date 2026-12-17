use super::super::QuestStateCatalogue;
use super::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};
use crate::quest::bewitched;

pub(super) fn append_bewitched_ingredients(
    state: &QuestStateCatalogue,
    journal: &mut QuestLogQuest,
) {
    for (key, name, text) in [
        (
            bewitched::SPIDER_FANGS,
            "Spider fangs",
            "You gathered three spider fangs for the brew.",
        ),
        (
            bewitched::DRY_WOOD,
            "Dry wood",
            "You gathered three dry pieces of wood for the brew.",
        ),
    ] {
        if let Some(track) = state.track(key).filter(|track| track.quest == journal.key) {
            journal.missions.push(QuestLogMission {
                name: name.into(),
                track: key.into(),
                start_value: track.max,
                end_value: track.max,
                journal: QuestJournal::Fixed(JournalText::Text(text.into())),
            });
        }
    }
}

pub(super) fn append_iceberg(state: &QuestStateCatalogue, entries: &mut Vec<QuestLogQuest>) {
    const QUEST: &str = "oteryn:quest.authored.chakoya_iceberg_mini_world_change";
    const PREFIX: &str = "oteryn:quest-progress/authored/chakoya_iceberg_mini_world_change";
    let steps = [
        (
            "s1",
            "Reach the iceberg",
            "Survey the entrance to the Chakoya Iceberg.",
        ),
        (
            "s2",
            "Defeat the raiders",
            "Defeat the Chakoya raiders inside the iceberg.",
        ),
        (
            "s3",
            "Visit the igloo",
            "Visit the northern igloo chamber after defeating the raiders.",
        ),
        (
            "s4",
            "Record the patrol",
            "Record the patrol at the coast after returning from the chamber.",
        ),
    ];
    let mut missions = Vec::new();
    for (stage, name, objective) in steps {
        let key = format!("{PREFIX}/{stage}");
        let Some(track) = state.track(&key).filter(|track| track.quest == QUEST) else {
            return;
        };
        let journal = if stage == "s4" {
            QuestJournal::PerStage(
                [
                    (track.initial, JournalText::Text(objective.into())),
                    (
                        track.max,
                        JournalText::Text("You recorded the completed iceberg patrol.".into()),
                    ),
                ]
                .into_iter()
                .collect(),
            )
        } else {
            QuestJournal::Fixed(JournalText::Text(objective.into()))
        };
        missions.push(QuestLogMission {
            name: name.into(),
            track: key,
            start_value: track.initial,
            end_value: track.max,
            journal,
        });
    }
    entries.retain(|entry| entry.key != QUEST);
    entries.push(QuestLogQuest {
        key: QUEST.into(),
        title: "Chakoya Iceberg".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((format!("{PREFIX}/s1"), 1)),
        hide_when_completed: false,
        missions,
    });
}
