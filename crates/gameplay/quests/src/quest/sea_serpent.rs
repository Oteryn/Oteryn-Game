//! Locked telescope outcomes from Crystal actions_bait.lua:37-82.
use super::{
    QuestRefusal, QuestTrackChange,
    world_callbacks::{NativeSelector, Position},
};

crate::quest::native_facts::objects::facts!("sea-serpent.json",
    quest: &'static str => text,
    fish: &'static str => text,
    source: &'static str => text,
    tracks: [&'static str; 6] => texts,
    messages: [&'static str; 17] => texts,
    ranges: [(i64, i64); 6] => ranges,
    telescope: Position => position,
    ordinal: u8 => u8,
    appearance: u16 => u16,
    switched_sides: u8 => u8,
    normal_sides: u8 => u8,
    variants: u8 => u8,
    active: i64 => i64,
    finished: i64 => i64,
    access: i64 => i64,
    escaping: i64 => i64,
    no_bait: i64 => i64,
    lost: i64 => i64,
    water: i64 => i64,
    speed: i64 => i64,
    located: i64 => i64,
    sighting: i64 => i64,
    water_end: u8 => u8,
    escape_face: u8 => u8,
    directions: u8 => u8,
);

const _: () = {
    assert!(FACTS.directions > 0 && FACTS.variants > 0);
    assert!(FACTS.normal_sides >= FACTS.variants && FACTS.switched_sides >= FACTS.variants);
    assert!(FACTS.water_end < FACTS.escape_face);
};

pub const QUEST: &str = FACTS.quest;
pub const FISH: &str = FACTS.fish;
pub const TRACKS: [&str; 6] = FACTS.tracks;
pub const RANGES: [(i64, i64); 6] = FACTS.ranges;
pub const SOURCE: &str = FACTS.source;
pub const TELESCOPE: NativeSelector = NativeSelector {
    position: FACTS.telescope,
    ordinal: FACTS.ordinal,
    appearance: FACTS.appearance,
};

pub(super) fn roll_sides(line: i64, bait: i64, direction: i64, switched: i64) -> Option<u8> {
    (line == FACTS.active && bait == 1 && direction == 0).then_some(if switched == 1 {
        FACTS.switched_sides
    } else {
        FACTS.normal_sides
    })
}

pub(super) fn evaluate(mut state: [i64; 6], roll: Option<u8>) -> Result<[i64; 6], QuestRefusal> {
    let [line, bait, direction, switched, ..] = state;
    if line != FACTS.active {
        return Err(QuestRefusal::StageMismatch);
    }
    state[5] = if bait == 0 {
        FACTS.no_bait
    } else if direction != 0 {
        state[2] = 0;
        state[3] = 0;
        FACTS.lost
    } else {
        let sides =
            roll_sides(line, bait, direction, switched).ok_or(QuestRefusal::StageMismatch)?;
        let index = roll
            .filter(|n| (1..=sides).contains(n))
            .ok_or(QuestRefusal::NotSupported)?
            - 1;
        let faces = sides / FACTS.variants;
        let appearance = index % faces + 1;
        let variant = index / faces;
        match appearance {
            n if n <= FACTS.water_end => FACTS.water,
            n if n <= FACTS.escape_face => {
                if variant % 2 == 1 {
                    state[1] = 0;
                }
                let phase = i64::from(variant / 2 / FACTS.directions);
                let direction = i64::from(variant / 2 % FACTS.directions);
                if appearance == FACTS.escape_face {
                    state[2] = FACTS.escaping;
                    FACTS.speed
                } else {
                    state[2] = direction + 1;
                    FACTS.sighting + phase * i64::from(FACTS.directions) + direction
                }
            }
            _ => {
                state[0] = FACTS.finished;
                state[4] = FACTS.access;
                FACTS.located
            }
        }
    };
    Ok(state)
}

pub(super) fn message(changes: &[QuestTrackChange]) -> Option<&'static str> {
    let observation = changes.iter().find(|change| change.track == TRACKS[5])?;
    const MESSAGES: [&str; 17] = FACTS.messages;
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
