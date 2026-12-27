//! Where a stagger throws the player.
use super::Stagger;
use crate::quest::world_callbacks::Position;
use serde_json::{Value, json};

const TILE: Position = Position {
    x: 32751,
    y: 31790,
    floor: -11,
};

fn row(value: Value) -> Result<Stagger, String> {
    let row: Stagger = serde_json::from_value(value).map_err(|error| error.to_string())?;
    row.check().map(|()| row)
}

/// Crystal movements_task_endurance.lua:14-31.
fn endurance() -> Value {
    json!({
        "key": "oteryn:stagger/bigfoot-burden/endurance",
        "positions": [{"x": 32751, "y": 31790, "floor": -11}],
        "of": 5,
        "outcomes": [
            {"draw": 1, "gasp": {"one_in": 10, "message": "<gasp>", "effect": 32}},
            {"draw": 2, "shift": {"y": 1}},
            {"draw": 3}
        ],
        "sources": ["fixture"]
    })
}

#[test]
fn two_draws_go_back_one_goes_south_and_two_go_on() -> Result<(), String> {
    let row = row(endurance())?;
    let origin = Position {
        x: 32750,
        y: 31791,
        ..TILE
    };
    let landing = |draw| {
        row.outcome(draw)
            .and_then(|outcome| outcome.landing(TILE, origin))
    };
    assert_eq!(landing(1), Some(origin));
    assert_eq!(landing(2), Some(Position { y: 31791, ..TILE }));
    assert_eq!(landing(3), Some(origin));
    assert!(row.outcome(4).is_none() && row.outcome(5).is_none());
    Ok(())
}

#[test]
fn a_wrong_stagger_is_refused() {
    for (field, value) in [
        ("positions", json!([])),
        ("of", json!(2)),
        ("outcomes", json!([])),
        ("outcomes", json!([{"draw": 1}, {"draw": 1}])),
        ("outcomes", json!([{"draw": 1, "shift": {}}])),
        ("sources", json!([])),
    ] {
        let mut wrong = endurance();
        wrong[field] = value;
        assert!(row(wrong).is_err(), "{field}");
    }
}
