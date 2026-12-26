//! The two native trial chests use Crystal's two loot pools.
use super::{Callback, Position, Trigger};

use super::timira_group::QUEST;
crate::quest::const_profile::profile! { "timira-chest.json";
    WATER: &'static str = water: text,
    CORRUPTION: &'static str = corruption: text,
    pub APPEARANCE: u16 = appearance: word,
    pub VISIBLE_CHANCE_BOUND: i32 = visible_chance_bound: signed,
    EQUIPMENT_THRESHOLD: i32 = equipment_threshold: signed,
    VALUABLES: [u16; 6] = valuables: word[6],
    EQUIPMENT: [u16; 13] = equipment: word[13],
    WATER_POSITION: Position = water_position: position,
    CORRUPTION_POSITION: Position = corruption_position: position,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Water,
    Corruption,
}

impl Room {
    pub const ALL: [Self; 2] = [Self::Water, Self::Corruption];

    pub const fn position(self) -> Position {
        match self {
            Self::Water => WATER_POSITION,
            Self::Corruption => CORRUPTION_POSITION,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Water => 0,
            Self::Corruption => 1,
        }
    }

    pub fn from_completed_crystal(key: &str) -> Option<Self> {
        match key {
            "oteryn:quest-callback/authored-within-the-tides/timira-shattered-water-open" => {
                Some(Self::Water)
            }
            "oteryn:quest-callback/authored-within-the-tides/timira-corrupted-water-open" => {
                Some(Self::Corruption)
            }
            _ => None,
        }
    }
}

pub fn room(callback: &Callback) -> Option<Room> {
    let room = match callback.key.as_str() {
        WATER => Room::Water,
        CORRUPTION => Room::Corruption,
        _ => return None,
    };
    (callback.quest == QUEST
        && callback.trigger == Trigger::Use
        && callback.effects.item_reward_per_use
        && callback.selector.position == Some(room.position())
        && callback.selector.appearance == Some(APPEARANCE)
        && callback.selector.native.as_ref().is_some_and(|source| {
            source.position == room.position()
                && source.appearance == APPEARANCE
                && source.ordinal == 0
        }))
    .then_some(room)
}

pub fn pool(draw: i32) -> Option<&'static [u16]> {
    // Crystal getLootRandom draws 0..100000; multiplier 4 with base rate 3
    // and no event modifier makes the <=200 cut inclusive at raw draw 24.
    (0..VISIBLE_CHANCE_BOUND)
        .contains(&draw)
        .then_some(if draw <= EQUIPMENT_THRESHOLD {
            EQUIPMENT.as_slice()
        } else {
            VALUABLES.as_slice()
        })
}
