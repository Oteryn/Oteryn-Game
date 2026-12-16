//! Journal for Norman’s independent daily construction jobs.
use super::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};
use crate::quest::{QuestStateCatalogue, venore_predecessor};

pub(super) fn append_journal(state: &QuestStateCatalogue, entries: &mut Vec<QuestLogQuest>) {
    if state.definition_hash(venore_predecessor::QUEST).is_some() {
        entries.push(venore());
    }
}

fn venore() -> QuestLogQuest {
    const PREFIX: &str = "oteryn:quest-progress/chosen/venore-daily/";
    let jobs = [
        (
            "maintenance",
            "Maintenance",
            [
                "Oil the nine construction machines.",
                "Maintenance reported.",
                "Maintenance bonus paid.",
            ],
        ),
        (
            "pathfinder",
            "Pathfinder",
            [
                "Deliver the grind stone and pathfinder kit.",
                "Deliveries reported.",
                "Pathfinder bonus paid.",
            ],
        ),
        (
            "sabotage",
            "Sabotage",
            [
                "Defeat five Little Corym Charlatans.",
                "Sabotage reported.",
                "Sabotage bonus paid.",
            ],
        ),
    ];
    QuestLogQuest {
        key: venore_predecessor::QUEST.into(),
        title: "Venore Daily Tasks Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((format!("{PREFIX}maintenance/stage"), 1)),
        hide_when_completed: false,
        missions: jobs
            .into_iter()
            .map(|(key, name, texts)| QuestLogMission {
                name: name.into(),
                track: format!("{PREFIX}{key}/stage"),
                start_value: 1,
                end_value: 3,
                journal: QuestJournal::PerStage(
                    (1..=3)
                        .zip(texts.map(|text| JournalText::Text(text.into())))
                        .collect(),
                ),
            })
            .collect(),
    }
}
