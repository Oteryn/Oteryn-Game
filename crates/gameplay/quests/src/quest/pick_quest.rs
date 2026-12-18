//! Pick Quest's journal follows the authored route and Al Dee's completed exchange.
use super::log::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};
use std::collections::BTreeMap;

pub const TRACK: &str = "oteryn:quest-progress/authored/pick-quest/stage";
pub const EXCHANGE: &str = "oteryn:quest-reward/pick-quest/exchange";

pub(super) fn journal() -> QuestLogQuest {
    QuestLogQuest {
        title: "Pick Quest".into(),
        key: "oteryn:quest.pick_quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((TRACK.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Al Dee's Pick".into(),
            track: TRACK.into(),
            start_value: 1,
            end_value: 3,
            journal: QuestJournal::PerStage(BTreeMap::from([
                (
                    1,
                    JournalText::Text("Find the Small Axe in the Rookgaard caves.".into()),
                ),
                (
                    2,
                    JournalText::Text("Take the Small Axe to Al Dee and ask for a pick.".into()),
                ),
                (
                    3,
                    JournalText::Text("Al Dee traded your Small Axe for a pick.".into()),
                ),
            ])),
        }],
    }
}
