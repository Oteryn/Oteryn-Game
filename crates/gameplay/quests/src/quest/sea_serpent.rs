//! Locked telescope outcomes from Crystal actions_bait.lua:37-82.
use super::{
    QuestRefusal, QuestTrackChange,
    world_callbacks::{NativeSelector, Position},
};

pub const QUEST: &str = "oteryn:quest.the_hunt_for_the_sea_serpent";
pub const FISH: &str = "oteryn:quest-progress/sea-serpent/fish";
pub const TRACKS: [&str; 6] = [
    "oteryn:quest-progress/sea-serpent/quest-line",
    "oteryn:quest-progress/sea-serpent/bait",
    "oteryn:quest-progress/sea-serpent/direction",
    "oteryn:quest-progress/sea-serpent/success-switch",
    "oteryn:quest-progress/sea-serpent/access",
    "oteryn:quest-progress/sea-serpent/observation",
];
pub const RANGES: [(i64, i64); 6] = [(1, 1), (0, 1), (0, 4), (0, 1), (0, 1), (0, 17)];
pub const SOURCE: &str = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_hunt_for_the_sea_serpent/actions_bait.lua:";
pub const TELESCOPE: NativeSelector = NativeSelector {
    position: Position {
        x: 31942,
        y: 31045,
        floor: -2,
    },
    ordinal: 2,
    appearance: 938,
};

pub(super) fn roll_sides(line: i64, bait: i64, direction: i64, switched: i64) -> Option<u8> {
    (line == 1 && bait == 1 && direction == 0).then_some(if switched == 1 { 240 } else { 216 })
}

pub(super) fn evaluate(mut state: [i64; 6], roll: Option<u8>) -> Result<[i64; 6], QuestRefusal> {
    let [line, bait, direction, switched, ..] = state;
    if line != 1 {
        return Err(QuestRefusal::StageMismatch);
    }
    state[5] = if bait == 0 {
        1
    } else if direction != 0 {
        state[2] = 0;
        state[3] = 0;
        2
    } else {
        let sides =
            roll_sides(line, bait, direction, switched).ok_or(QuestRefusal::StageMismatch)?;
        let index = roll
            .filter(|n| (1..=sides).contains(n))
            .ok_or(QuestRefusal::NotSupported)?
            - 1;
        let faces = sides / 24;
        let appearance = index % faces + 1;
        let variant = index / faces;
        match appearance {
            1..=4 => 3,
            5..=9 => {
                if variant % 2 == 1 {
                    state[1] = 0;
                }
                let phase = i64::from(variant / 2 / 3);
                let direction = i64::from(variant / 2 % 3);
                if appearance == 9 {
                    state[2] = 4;
                    4
                } else {
                    state[2] = direction + 1;
                    6 + phase * 3 + direction
                }
            }
            _ => {
                state[0] = 2;
                state[4] = 1;
                5
            }
        }
    };
    Ok(state)
}

pub(super) fn message(changes: &[QuestTrackChange]) -> Option<&'static str> {
    let observation = changes.iter().find(|change| change.track == TRACKS[5])?;
    const MESSAGES: [&str; 17] = [
        "You should set a new bait first.",
        "Oops! You lost it.",
        "You see water as far as the eye can reach. No sea serpent in sight.",
        "It's getting away! You should tell the captain to gain speed!",
        "There are multiple shadows under the surface. This has to be the right location.",
        "You see dot under the surface straight ahead of you.",
        "You see dot under the surface. It is to the starboard side.",
        "You see dot under the surface. It is on the larboard side.",
        "You see a dot under the surface straight ahead of you.",
        "You see a dot under the surface. It is to the starboard side.",
        "You see a dot under the surface. It is on the larboard side.",
        "You see a shadow under the surface straight ahead of you.",
        "You see a shadow under the surface. It is to the starboard side.",
        "You see a shadow under the surface. It is on the larboard side.",
        "You see a huge shadow under the surface straight ahead of you.",
        "You see a huge shadow under the surface. It is to the starboard side.",
        "You see a huge shadow under the surface. It is on the larboard side.",
    ];
    MESSAGES
        .get(usize::try_from(observation.after.checked_sub(1)?).ok()?)
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::{loader::load_embedded_quest_state, log::loader::load_embedded_quest_log};

    #[test]
    fn sea_serpent_rolls_match_donor_probabilities() -> Result<(), QuestRefusal> {
        for (switched, sides, expected) in [(0, 216, [96, 96, 24, 0]), (1, 240, [96, 96, 24, 24])] {
            let mut counts = [0; 4];
            let mut bait_lost = 0;
            for roll in 1..=sides {
                let [line, bait, direction, _, access, observation] =
                    evaluate([1, 1, 0, switched, 0, 0], Some(roll))?;
                match observation {
                    3 => counts[0] += 1,
                    6..=17 => {
                        assert_eq!(direction, (observation - 6) % 3 + 1);
                        counts[1] += 1;
                    }
                    4 => {
                        assert_eq!(direction, 4);
                        counts[2] += 1;
                    }
                    5 => {
                        assert_eq!((line, access), (2, 1));
                        counts[3] += 1;
                    }
                    _ => return Err(QuestRefusal::NotSupported),
                }
                bait_lost += 1 - bait;
            }
            assert_eq!(counts, expected);
            assert_eq!(bait_lost, 60);
        }
        Ok(())
    }

    #[test]
    fn sea_serpent_bait_and_lost_sighting_retry_require_no_roll() -> Result<(), QuestRefusal> {
        assert_eq!(evaluate([1, 0, 3, 1, 0, 0], None)?, [1, 0, 3, 1, 0, 1]);
        assert_eq!(evaluate([1, 1, 3, 1, 0, 0], None)?, [1, 1, 0, 0, 0, 2]);
        assert_eq!(
            evaluate([1, 1, 0, 1, 0, 0], None),
            Err(QuestRefusal::NotSupported)
        );
        assert_eq!(
            evaluate([2, 1, 0, 1, 1, 5], None),
            Err(QuestRefusal::StageMismatch)
        );
        Ok(())
    }

    #[test]
    fn sea_serpent_embedded_catalogue_connects_telescope_access_and_journal() -> Result<(), String>
    {
        let lowered =
            load_embedded_quest_state("sea-serpent-test").map_err(|err| format!("{err:?}"))?;
        let catalogue = lowered.catalogue();
        let callbacks = super::super::world_callbacks::load_for(catalogue)?;
        let telescope = callbacks
            .iter()
            .find(|c| {
                c.native_rule == Some(super::super::native_rules::NativeRule::SeaSerpentTelescope)
            })
            .ok_or("telescope")?;
        let transition = catalogue
            .transition(&telescope.key)
            .ok_or("telescope transition")?;
        let stored = TRACKS
            .into_iter()
            .zip([1, 1, 0, 1, 0, 0])
            .map(|(key, value)| (key.to_owned(), value))
            .collect();
        let changes = catalogue
            .evaluate_with_roll(transition, &stored, 0, Some(10))
            .map_err(|err| format!("{err:?}"))?;
        assert_eq!(
            telescope.committed_message(&changes),
            Some(
                "There are multiple shadows under the surface. This has to be the right location."
            )
        );
        assert!(
            changes
                .iter()
                .any(|change| change.track == TRACKS[4] && change.after == 1)
        );
        assert_eq!(
            callbacks
                .iter()
                .filter(|c| c.quest == QUEST && c.is_read_only() && c.head_equipment().is_some())
                .count(),
            2
        );
        let journal = load_embedded_quest_log(&lowered)?;
        let entry = journal
            .content
            .active()
            .quests()
            .iter()
            .find(|entry| entry.key == QUEST)
            .ok_or("Sea Serpent journal")?;
        assert_eq!(entry.missions.len(), 2);
        assert!(
            entry
                .missions
                .iter()
                .any(|mission| mission.track == TRACKS[0] && mission.end_value == 2)
        );
        assert!(telescope.committed_effect(&changes).is_some());
        Ok(())
    }

    #[test]
    fn sea_serpent_captain_uses_item_transit_and_storage_planners()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::quest::npc_rules::{
            NpcInventorySnapshot, NpcItemKey, NpcRuleCatalog, NpcRuleInput, NpcRuleTrigger,
        };
        use std::collections::BTreeMap;

        let lowered =
            load_embedded_quest_state("sea-serpent-captain").map_err(|err| format!("{err:?}"))?;
        let npc = "oteryn:npc.captain_haba";
        let source = NpcRuleCatalog::runtime()?
            .admitted_for_npc(npc, lowered.catalogue())?
            .ok_or("Captain Haba admitted programme")?;
        let keys = source.item_exchange_keys(npc).ok_or("fish custody")?;
        assert_eq!(keys.len(), 4);
        let mut inventory = NpcInventorySnapshot {
            items: keys
                .into_iter()
                .map(|item| {
                    (
                        NpcItemKey {
                            item,
                            subtype: None,
                        },
                        5,
                    )
                })
                .collect(),
            ..Default::default()
        };
        let mut tracks = BTreeMap::from([(FISH.to_owned(), 1)]);
        fn input<'a>(
            message: &'a str,
            topic: i32,
            tracks: &'a BTreeMap<String, i64>,
            inventory: &'a NpcInventorySnapshot,
        ) -> NpcRuleInput<'a> {
            static EMPTY_OUTFITS: BTreeMap<u16, u8> = BTreeMap::new();
            NpcRuleInput {
                npc: "oteryn:npc.captain_haba",
                trigger: NpcRuleTrigger::Say,
                message,
                player_name: None,
                topic,
                tracks,
                inventory,
                now_epoch_seconds: 0,
                calendar_month: 1,
                premium_current: true,
                level: 61,
                vocation: "Knight",
                sex: 0,
                outfits: &EMPTY_OUTFITS,
            }
        }
        for stage in 2..=5 {
            let plan = source
                .plan_item_exchange(&input("bait", 0, &tracks, &inventory))?
                .ok_or("fish hand-in")?;
            assert_eq!(plan.track_changes[0].after, stage);
            inventory = plan.inventory_after;
            tracks.insert(FISH.into(), stage);
        }
        assert!(inventory.items.values().all(|count| *count == 0));
        let depart = source
            .plan_storage_teleport(&input("yes", 2, &tracks, &inventory))?
            .ok_or("departure")?;
        assert_eq!(depart.destination.floor, -6);
        for change in depart.source.track_changes {
            tracks.insert(change.key, change.after);
        }
        tracks.insert(TRACKS[2].into(), 2);
        for (word, expected) in [("straight", 0), ("starboard", 1)] {
            let plan = source
                .plan_storage(&input(word, 0, &tracks, &inventory))?
                .ok_or("direction response")?;
            assert!(
                plan.track_changes
                    .iter()
                    .any(|change| change.key == TRACKS[2] && change.after == 0)
            );
            let switched = plan
                .track_changes
                .iter()
                .find(|change| change.key == TRACKS[3])
                .map_or(0, |change| change.after);
            assert_eq!(switched, expected);
        }
        let port = source
            .plan_storage_teleport(&input("yes", 4, &tracks, &inventory))?
            .ok_or("return")?;
        assert_eq!(port.destination.floor, -6);
        Ok(())
    }
}
