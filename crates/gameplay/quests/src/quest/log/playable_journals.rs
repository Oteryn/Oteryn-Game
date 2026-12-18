//! Journal entries for playable callbacks without a donor quest-log record.

use super::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};

const SPIRIT: &str = "oteryn:quest.the_spirit_will_get_you_quest";
const SPIRIT_STAGE: &str = "oteryn:quest-progress/l6/spirit/stage";

const TWENTY_MILES: &str = "oteryn:quest.twenty_miles_beneath_the_sea_quest";
const BRANDON_STAGE: &str = "oteryn:quest-progress/qc/twenty_miles/stage";

const WARMASTER: &str = "oteryn:quest.warmaster_outfits_quest";
const WARMASTER_BASE: &str = "oteryn:quest-progress/quest/u8_54/the_new_frontier/questline";
const WARMASTER_OUTFIT_EARNED: i64 = 27;
const WARMASTER_LAST_STAGE: i64 = 29;
const WARMASTER_CREST: &str =
    "oteryn:quest-progress/quest/u8_54/the_new_frontier/warmaster_addon_1";
const WARMASTER_TRIBAL: &str =
    "oteryn:quest-progress/quest/u8_54/the_new_frontier/warmaster_addon_2";

const WAYFARER: &str = "oteryn:quest.wayfarer_outfits_quest";
const WAYFARER_BASE: &str = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission12";
const WAYFARER_CAPE: &str = "oteryn:quest-progress/wayfarer_outfit";
const WAYFARER_HAT: &str = "oteryn:quest-progress/wayfarer_outfit_1";

pub(super) fn uses_parent_track(quest: &str, owner: &str, track: &str) -> bool {
    matches!(
        (quest, owner, track),
        (
            WARMASTER,
            "oteryn:quest.the_new_frontier_quest",
            WARMASTER_BASE | WARMASTER_CREST | WARMASTER_TRIBAL
        ) | (
            WAYFARER,
            "oteryn:quest.wrath_of_the_emperor_quest",
            WAYFARER_BASE
        )
    )
}

// Warmaster's outfit and both addons use their published New Frontier tracks.
pub(super) fn projects_existing_warmaster(state: &super::QuestStateCatalogue, quest: &str) -> bool {
    quest == WARMASTER
        && [WARMASTER_BASE, WARMASTER_CREST, WARMASTER_TRIBAL]
            .iter()
            .all(|key| {
                state
                    .track(key)
                    .is_some_and(|track| uses_parent_track(quest, &track.quest, key))
            })
}

// The New Frontier questline keeps advancing after the wardrobe grants the outfit
// (Chrak writes 28 and 29), so the outfit mission stays visible through 29 and is
// done from the stage the wardrobe writes.
pub(super) fn done_value(quest: &str, track: &str, end_value: i64) -> i64 {
    if quest == WARMASTER && track == WARMASTER_BASE {
        WARMASTER_OUTFIT_EARNED
    } else {
        end_value
    }
}

pub(super) fn is_outfit(quest: &str) -> bool {
    matches!(quest, WARMASTER | WAYFARER)
}

pub(super) fn entries() -> [QuestLogQuest; 4] {
    [
        entry(
            SPIRIT,
            "The Spirit Will Get You Quest",
            SPIRIT_STAGE,
            1,
            vec![QuestLogMission {
                name: "The Crone's Wills".into(),
                track: SPIRIT_STAGE.into(),
                start_value: 1,
                end_value: 2,
                journal: QuestJournal::PerStage(
                    [
                        (
                            1,
                            "Find the three faded wills and return to the Cranky Lizard Crone.",
                        ),
                        (
                            2,
                            "You found the three faded wills and heard the Crone's confession.",
                        ),
                    ]
                    .into_iter()
                    .map(|(stage, text)| (stage, JournalText::Text(text.into())))
                    .collect(),
                ),
            }],
        ),
        entry(
            TWENTY_MILES,
            "Twenty Miles Beneath the Sea Quest",
            BRANDON_STAGE,
            1,
            vec![QuestLogMission {
                name: "Mr Brandon's Request".into(),
                track: BRANDON_STAGE.into(),
                // Brandon's later assignments advance this stage through 23
                // (content/quests/npc-callbacks/qc-twenty-miles.json).
                start_value: 1,
                end_value: 23,
                journal: QuestJournal::PerStage(
                    (1..=23)
                        .map(|stage| {
                            let text = if stage < 6 {
                                "You accepted Mr Brandon's request to find his wedding ring."
                            } else {
                                "You returned Mr Brandon's wedding ring."
                            };
                            (stage, JournalText::Text(text.into()))
                        })
                        .collect(),
                ),
            }],
        ),
        entry(
            WARMASTER,
            "Warmaster Outfits Quest",
            WARMASTER_BASE,
            26,
            vec![
                QuestLogMission {
                    name: "Warmaster Outfit".into(),
                    track: WARMASTER_BASE.into(),
                    start_value: 26,
                    end_value: WARMASTER_LAST_STAGE,
                    journal: QuestJournal::PerStage(
                        (26..=WARMASTER_LAST_STAGE)
                            .map(|stage| {
                                let text = if stage < WARMASTER_OUTFIT_EARNED {
                                    "Open the wardrobe to claim the Warmaster outfit."
                                } else {
                                    "You earned the Warmaster outfit."
                                };
                                (stage, JournalText::Text(text.into()))
                            })
                            .collect(),
                    ),
                },
                milestone(
                    "Nobori Addon",
                    WARMASTER_CREST,
                    1,
                    "You gave Cael the serpent crest.",
                ),
                milestone(
                    "Kabuto Addon",
                    WARMASTER_TRIBAL,
                    1,
                    "You gave Cael the tribal crest.",
                ),
            ],
        ),
        entry(
            WAYFARER,
            "Wayfarer Outfits Quest",
            WAYFARER_BASE,
            1,
            vec![
                milestone(
                    "Wayfarer Outfit",
                    WAYFARER_BASE,
                    1,
                    "You earned the Wayfarer outfit.",
                ),
                milestone(
                    "Cape Addon",
                    WAYFARER_CAPE,
                    1,
                    "You gave the Crone the old cape.",
                ),
                milestone(
                    "Sedge Hat Addon",
                    WAYFARER_HAT,
                    1,
                    "You gave the Crone the sedge hat.",
                ),
            ],
        ),
    ]
}

fn entry(
    key: &str,
    title: &str,
    start_track: &str,
    start_value: i64,
    missions: Vec<QuestLogMission>,
) -> QuestLogQuest {
    QuestLogQuest {
        key: key.into(),
        title: title.into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((start_track.into(), start_value)),
        hide_when_completed: false,
        missions,
    }
}

fn milestone(name: &str, track: &str, value: i64, text: &str) -> QuestLogMission {
    QuestLogMission {
        name: name.into(),
        track: track.into(),
        start_value: value,
        end_value: value,
        journal: QuestJournal::Fixed(JournalText::Text(text.into())),
    }
}
