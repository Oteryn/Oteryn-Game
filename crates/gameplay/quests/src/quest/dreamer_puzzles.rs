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
#[test]
fn embedded_board_loads() {
    std::sync::LazyLock::force(&BOARD);
}
pub const TOKENS: &std::sync::LazyLock<[(u16, u16, u16); 9]> = &BOARD;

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

#[cfg(test)]
#[test]
fn dreamer_catalogue_invariants() {
    assert_eq!(
        DATA.wall_controls
            .iter()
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

#[test]
fn dreamer_board_enters_well_room_before_bed() -> Result<(), String> {
    let rows: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/authored-bindings/dreamers_challenge_journey.json"
    ))
    .map_err(|e| e.to_string())?;
    let stages = rows["quests"][0]["stages"].as_array().ok_or("stages")?;
    let stage = |key: &str| -> Result<Callback, String> {
        let row = stages
            .iter()
            .find(|s| s["key"] == key)
            .ok_or_else(|| format!("no {key}"))?;
        serde_json::from_value(row["trigger"]["callback"].clone()).map_err(|e| e.to_string())
    };
    let board = stage("board-exit")?;
    assert_eq!(
        board.teleport,
        Some(Position {
            x: 32874,
            y: 32275,
            floor: -14
        })
    );
    assert_eq!(board.offerings.len(), TOKENS.len());
    let wells = stage("wells")?;
    assert_eq!(wells.passages.len(), 4);
    let exit = stage("dream-room")?;
    assert_eq!(
        exit.teleport,
        Some(Position {
            x: 32920,
            y: 32296,
            floor: -13
        })
    );
    assert_eq!(exit.offerings.len(), 3);
    for well in &wells.passages {
        assert!(
            exit.passages
                .iter()
                .any(|restore| restore.position == well.position
                    && Some(restore.appearance) == well.replacement
                    && restore.replacement == Some(well.appearance))
        );
    }
    Ok(())
}
