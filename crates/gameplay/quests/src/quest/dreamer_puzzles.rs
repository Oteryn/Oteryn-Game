//! Crystal 201189f Dreamer's Challenge physical puzzle controls.
use super::world_callbacks::{Callback, Position, Trigger};

pub const WALL_EXIT: &str = "oteryn:quest-callback/dreamers-challenge/wall-exit";
pub const BOARD_EXIT: &str = "oteryn:quest-callback/dreamers-challenge/board-exit";

crate::quest::const_facts::facts!(include_str!("../../../../../content/quests/dreamer-wall.json"),
    source: Key,
    wall_controls: [(u16,u16);4],
);
const _: &str = DATA.source;
pub const WALL_CONTROLS: [(u16, u16); 4] = DATA.wall_controls;
// Crystal movement_tic_teleport.lua:8-50. Use the authored board requirements
// directly, without calling the callback loader (which checks these tokens).
#[allow(clippy::expect_used)] // An invalid embedded board is a build defect.
static BOARD: std::sync::LazyLock<[(u16, u16, u16); 9]> = std::sync::LazyLock::new(|| {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/authored-bindings/dreamers_challenge_journey.json"
    ))
    .expect("Dreamer stages");
    let callback = data["quests"][0]["stages"]
        .as_array()
        .expect("stages")
        .iter()
        .map(|s| &s["trigger"]["callback"])
        .find(|c| c["key"] == BOARD_EXIT)
        .expect("board exit");
    let rows = callback["world_requirements"]
        .as_array()
        .expect("board requirements");
    assert_eq!(rows.len(), 9);
    std::array::from_fn(|i| {
        let position: Position =
            serde_json::from_value(rows[i]["position"].clone()).expect("token position");
        let id = rows[i]["ground_stack"][0]["item"]
            .as_str()
            .and_then(|k| k.strip_prefix("oteryn:item.tibia.i"))
            .and_then(|id| id.parse().ok())
            .expect("token item");
        (position.x, position.y, id)
    })
});
pub const TOKENS: &std::sync::LazyLock<[(u16, u16, u16); 9]> = &BOARD;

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

#[cfg(test)]
#[test]
fn dreamer_catalogue_invariants() {
    assert_eq!(
        DATA.wall_controls
            .iter()
            .map(|r| r)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
    assert_eq!(
        TOKENS
            .iter()
            .map(|&(x, y, _)| (x, y))
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        9
    );
}
