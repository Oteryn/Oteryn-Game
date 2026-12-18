//! Crystal 201189f Dreamer's Challenge physical puzzle controls.
use super::world_callbacks::{Callback, Position, Trigger};

pub const WALL_EXIT: &str = "oteryn:quest-callback/dreamers-challenge/wall-exit";
pub const BOARD_EXIT: &str = "oteryn:quest-callback/dreamers-challenge/board-exit";

pub const WALL_CONTROLS: [(u16, u16); 4] = [
    (32763, 32291),
    (32761, 32291),
    (32763, 32289),
    (32761, 32289),
];
pub const TOKENS: [(u16, u16, u16); 9] = [
    (32845, 32264, 3548),
    (32843, 32266, 3548),
    (32843, 32268, 3548),
    (32845, 32268, 3548),
    (32844, 32267, 3548),
    (32840, 32269, 3548),
    (32841, 32269, 3547),
    (32840, 32268, 3547),
    (32842, 32267, 3547),
];

pub(crate) fn token_requirements(callback: &Callback) -> bool {
    callback.key == BOARD_EXIT
        && callback.quest == super::dreamer_fire_bug::QUEST
        && callback.trigger == Trigger::StepIn
        && callback.world_requirements.len() == TOKENS.len()
        && TOKENS.iter().all(|&(x, y, id)| {
            callback.world_requirements.iter().any(|requirement| {
                requirement.position == (Position { x, y, floor: -14 })
                    && requirement.appearance == 0
                    && !requirement.hidden
                    && requirement.ground.is_none()
                    && requirement.ground_stack.as_deref().is_some_and(|stack| {
                        let [entry] = stack else { return false };
                        entry.count == 1 && entry.item == format!("oteryn:item.tibia.i{id}")
                    })
            })
        })
}
