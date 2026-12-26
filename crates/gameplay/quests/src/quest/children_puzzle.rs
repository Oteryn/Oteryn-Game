//! Children of the Revolution: Crystal 9f5a72c actions_mission4_levers_puzzle.lua:1-70.
//! OTS_HYPOTHESIS_ONLY; exact four-cell state, five switches and completion branches.
use super::world_callbacks::{Callback, Position, Storage};

crate::quest::native_facts::objects::facts!("children-puzzle.json",
    prefix: &'static str => text,
    quest: &'static str => text,
    questline: &'static str => text,
    mission: &'static str => text,
    speech: &'static str => text,
    citation: &'static str => text,
    cells: [Position; 4] => positions,
    pairs: [[u16; 2]; 4] => pairs,
    solved: [u16; 4] => ids,
    masks: [u8; 5] => masks,
    first_lever: Position => position,
    action: u16 => u16,
    lever: u16 => u16,
    pulled: u16 => u16,
    reset_ms: u32 => u32,
    active: i64 => i64,
    completed: i64 => i64,
    mission_min: i64 => i64,
    mission_complete: i64 => i64,
);

const _: () = assert!(FACTS.first_lever.y as usize + MASKS.len() <= u16::MAX as usize + 1);

pub const CELLS: [Position; 4] = FACTS.cells;
pub const PAIRS: [[u16; 2]; 4] = FACTS.pairs;
pub const SOLVED: [u16; 4] = FACTS.solved;
pub const SPEECH: &str = FACTS.speech;
const MASKS: [u8; 5] = FACTS.masks;

pub fn binding(key: &str) -> Option<(usize, bool)> {
    let (index, branch) = key.strip_prefix(FACTS.prefix)?.split_once('/')?;
    let index = index
        .parse::<usize>()
        .ok()
        .filter(|index| *index < MASKS.len())?;
    Some((
        index,
        match branch {
            "ordinary" => false,
            "solved" => true,
            _ => return None,
        },
    ))
}

pub fn toggle(index: usize, mut state: [u16; 4]) -> Option<[u16; 4]> {
    let mask = *MASKS.get(index)?;
    for (cell, pair) in PAIRS.iter().enumerate() {
        let side = pair.iter().position(|id| *id == state[cell])?;
        if mask & (1 << cell) != 0 {
            state[cell] = pair[1 - side];
        }
    }
    Some(state)
}

pub(crate) fn callbacks() -> Vec<Callback> {
    let mut callbacks = Vec::new();
    for index in 0..MASKS.len() {
        for solved in [false, true] {
            let mut callback = super::source_world_objects::uneasy_crystal();
            callback.key = format!(
                "{}{index}/{}",
                FACTS.prefix,
                if solved { "solved" } else { "ordinary" }
            );
            callback.quest = FACTS.quest.into();
            callback.selector.native = None;
            callback.selector.action = Some(FACTS.action);
            callback.selector.appearance = Some(FACTS.lever);
            callback.selector.position = Some(Position {
                y: FACTS.first_lever.y + index as u16,
                ..FACTS.first_lever
            });
            callback.lever = Some([FACTS.lever, FACTS.pulled]);
            callback.reversible = true;
            callback.effects.transform = None;
            callback.effects.reset_after_ms = Some(FACTS.reset_ms);
            callback.storage = vec![Storage {
                set_if: None,
                add: None,
                read_only: false,
                track: FACTS.questline.into(),
                minimum: FACTS.active,
                maximum: FACTS.active,
                set: if solved {
                    FACTS.completed
                } else {
                    FACTS.active
                },
                preserve: !solved,
                increment: false,
                at_least: false,
            }];
            if solved {
                callback.effects.player_speech = Some(SPEECH.into());
                callback.storage.push(Storage {
                    add: None,
                    read_only: false,
                    set_if: None,
                    track: FACTS.mission.into(),
                    minimum: FACTS.mission_min,
                    maximum: FACTS.mission_complete,
                    set: FACTS.mission_complete,
                    preserve: false,
                    increment: false,
                    at_least: false,
                });
            }
            callback.sources = vec![FACTS.citation.into()];
            callbacks.push(callback);
        }
    }
    callbacks
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn children_all_five_levers_toggle_exact_cells_and_are_involutions() -> Result<(), String> {
        for (index, mask) in MASKS.iter().enumerate() {
            for bits in 0..16_u8 {
                let state =
                    std::array::from_fn(|cell| PAIRS[cell][usize::from(bits & (1 << cell) != 0)]);
                let after = toggle(index, state).ok_or("toggle")?;
                for cell in 0..4 {
                    assert_eq!(after[cell] != state[cell], *mask & (1 << cell) != 0);
                }
                assert_eq!(toggle(index, after), Some(state));
            }
        }
        assert_eq!(toggle(0, [0; 4]), None);
        assert_eq!(toggle(5, SOLVED), None);
        Ok(())
    }
}

#[cfg(test)]
#[path = "children_puzzle_catalogue_tests.rs"]
mod catalogue_tests;
