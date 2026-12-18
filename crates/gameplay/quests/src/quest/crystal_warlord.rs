//! Crystal Warlord's journal reads the three committed voucher entitlements.

use super::log::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};

pub const QUEST: &str = "oteryn:quest.crystal_warlord_outfits_quest";
pub const GRANTS: [&str; 3] = [
    "oteryn:item-grant.outfit.512-513.base",
    "oteryn:item-grant.outfit.512-513.addon1",
    "oteryn:item-grant.outfit.512-513.addon2",
];
pub const TRACKS: [&str; 3] = [
    "oteryn:quest-progress/crystal-warlord/base",
    "oteryn:quest-progress/crystal-warlord/cape-and-mask",
    "oteryn:quest-progress/crystal-warlord/shield-and-club",
];

pub(super) fn journal() -> QuestLogQuest {
    let missions = TRACKS
        .into_iter()
        .zip([
            (
                "Crystal Warlord Base Outfit",
                "You redeemed Gnomish Voucher Type CB.",
            ),
            ("Cape and Mask", "You redeemed Gnomish Voucher Type CA1."),
            ("Shield and Club", "You redeemed Gnomish Voucher Type CA2."),
        ])
        .map(|(track, (name, text))| QuestLogMission {
            name: name.into(),
            track: track.into(),
            start_value: 1,
            end_value: 1,
            journal: QuestJournal::Fixed(JournalText::Text(text.into())),
        })
        .collect();
    QuestLogQuest {
        key: QUEST.into(),
        title: "Crystal Warlord Outfits Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((TRACKS[0].into(), 1)),
        hide_when_completed: false,
        missions,
    }
}
