use super::super::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};
use crate::quest::QuestStateCatalogue;

pub(super) fn append(state: &QuestStateCatalogue, entries: &mut Vec<QuestLogQuest>) {
    let missions: &[(&str, &str, &[(&str, i64, &str)])] = &[
        (
            "asura_palace_quest",
            "Asura Palace",
            &[
                (
                    "authored/asura_palace_quest/s1",
                    1,
                    "Enter the Asura Palace.",
                ),
                (
                    "engenc/asura/s2/opened",
                    1,
                    "Defeat the Destroyers and open their chamber door.",
                ),
                (
                    "engenc/asura/s3/opened",
                    1,
                    "Clear the Greater Fire Elementals and open their chamber door.",
                ),
                (
                    "engenc/asura/s4/opened",
                    1,
                    "Clear the Greater Energy Elementals and open their chamber door.",
                ),
                ("engenc/asura/s5/count", 1, "Defeat the Flaming Orchid."),
                (
                    "engenc/asura/s6/claimed",
                    1,
                    "Recover the palace gems from the treasure chest.",
                ),
            ],
        ),
        (
            "bewitched",
            "Bewitched",
            &[
                (
                    "authored/bewitched/s1",
                    1,
                    "Find the witches' chamber beneath Green Claw Swamp.",
                ),
                ("authored/bewitched/s2", 1, "Collect three Spider Fangs."),
                (
                    "authored/bewitched/s3",
                    1,
                    "Collect three Dry Pieces of Wood.",
                ),
                (
                    "authored/bewitched/armed",
                    1,
                    "Contribute the ingredients, then check the witches' cauldron.",
                ),
                (
                    "authored/bewitched/s5",
                    1,
                    "Defeat a Bane Bringer in the caves below.",
                ),
                (
                    "authored/bewitched/s6",
                    1,
                    "Record your defense at the witches' brew table.",
                ),
            ],
        ),
        (
            "cartography_101_quest",
            "Cartography 101",
            &[
                (
                    "cartography-101/survey",
                    1,
                    "Obtain the survey map from Rotem Valos.",
                ),
                (
                    "cartography-101/survey",
                    2,
                    "Use the map at the Asura Palace.",
                ),
                (
                    "cartography-101/survey",
                    3,
                    "Use the map at the Dryad Gardens.",
                ),
                (
                    "cartography-101/survey",
                    4,
                    "Use the map at the Blood Shrine in Edron.",
                ),
                (
                    "cartography-101/survey",
                    5,
                    "Report the survey to Rotem Valos.",
                ),
            ],
        ),
        (
            "chakoya_iceberg_mini_world_change",
            "Chakoya Iceberg",
            &[
                (
                    "authored/chakoya_iceberg_mini_world_change/s1",
                    1,
                    "Reach the iceberg north of Port Hope.",
                ),
                (
                    "authored/chakoya_iceberg_mini_world_change/s2",
                    3,
                    "Defeat three Chakoyas in the iceberg.",
                ),
                (
                    "authored/chakoya_iceberg_mini_world_change/s3",
                    1,
                    "Visit the northern igloo chamber.",
                ),
                (
                    "authored/chakoya_iceberg_mini_world_change/s4",
                    1,
                    "Inspect the furnishings to record the patrol.",
                ),
            ],
        ),
    ];
    for (slug, title, steps) in missions {
        let key = format!("oteryn:quest.authored.{slug}");
        let progress = |suffix: &str| format!("oteryn:quest-progress/{suffix}");
        if !steps.iter().all(|(suffix, _, _)| {
            state
                .track(&progress(suffix))
                .is_some_and(|track| track.quest == key)
        }) {
            continue;
        }
        entries.retain(|entry| entry.key != key);
        entries.push(QuestLogQuest {
            key,
            title: (*title).into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((progress(steps[0].0), 1)),
            hide_when_completed: false,
            missions: steps
                .iter()
                .map(|(suffix, end, text)| QuestLogMission {
                    name: (*text).into(),
                    track: progress(suffix),
                    start_value: 0,
                    end_value: *end,
                    journal: QuestJournal::Fixed(JournalText::Text((*text).into())),
                })
                .collect(),
        });
    }
}
