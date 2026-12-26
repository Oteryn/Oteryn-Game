//! Crystal 201189f Dreamer's Challenge physical puzzle controls.
use super::world_callbacks::{Callback, Position, Trigger};

mod settings {
    use crate::quest::native_facts::facts;
    facts! {
        "../../../../../content/quests/native-facts/dreamer-exits.json",
        pub WALL_EXIT: text,
        pub BOARD_EXIT: text,
        pub(super) BOARD_FLOOR: i8,
    }
}
use settings::BOARD_FLOOR;
pub use settings::{BOARD_EXIT, WALL_EXIT};

#[test]
fn loads_dreamer_exits() -> Result<(), serde_json::Error> {
    let parsed: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/native-facts/dreamer-exits.json"
    ))?;
    assert_eq!(
        parsed,
        serde_json::json!({"WALL_EXIT":WALL_EXIT,"BOARD_EXIT":BOARD_EXIT,"BOARD_FLOOR":BOARD_FLOOR})
    );
    Ok(())
}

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
                requirement.position
                    == (Position {
                        x,
                        y,
                        floor: BOARD_FLOOR,
                    })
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
