//! The two native trial chests use Crystal's two loot pools.
use super::{Callback, Position, Trigger};

const QUEST: &str = "oteryn:quest.within_the_tides_quest";
const WATER: &str = "oteryn:quest-callback/authored-within-the-tides/timira-water-chest";
const CORRUPTION: &str = "oteryn:quest-callback/authored-within-the-tides/timira-corruption-chest";
pub const APPEARANCE: u16 = 39390;
pub const VISIBLE_CHANCE_BOUND: i32 = 100_001;
const EQUIPMENT_THRESHOLD: i32 = 24;
const VALUABLES: [u16; 6] = [3043, 32626, 30061, 32622, 33778, 33779];
const EQUIPMENT: [u16; 13] = [
    39164, 39166, 39158, 39161, 39165, 39167, 39155, 39156, 39157, 39162, 39163, 39159, 39160,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Water,
    Corruption,
}

impl Room {
    pub const ALL: [Self; 2] = [Self::Water, Self::Corruption];

    pub const fn position(self) -> Position {
        match self {
            Self::Water => Position {
                x: 33789,
                y: 32699,
                floor: -10,
            },
            Self::Corruption => Position {
                x: 33802,
                y: 32703,
                floor: -9,
            },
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
