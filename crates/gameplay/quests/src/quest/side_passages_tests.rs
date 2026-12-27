use super::*;
use crate::quest::world_callbacks::{self, Trigger};
use serde_json::{Value, json};

fn read(value: Value) -> Result<SidePassage, String> {
    let row: SidePassage = serde_json::from_value(value).map_err(|error| error.to_string())?;
    row.check().map(|()| row)
}

fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

#[test]
fn the_metal_wall_is_crossed_from_both_sides() -> Result<(), String> {
    // Crystal actions_scarlett.lua:91-95: y 32666 lands at 32668, every other tile at 32666.
    let row = read(json!({
        "callback": "oteryn:quest-callback/test/wall",
        "axis": "y", "shift": 1, "level_lands_lower": true, "sources": ["fixture"]
    }))?;
    let wall = at(33395, 32667, -6);
    for (from, to) in [
        (at(33395, 32666, -6), Some(at(33395, 32668, -6))),
        (at(33394, 32666, -6), Some(at(33395, 32668, -6))),
        (at(33395, 32668, -6), Some(at(33395, 32666, -6))),
        (at(33394, 32667, -6), Some(at(33395, 32666, -6))),
        (at(33395, 32668, -7), None),
    ] {
        assert_eq!(row.destination(wall, from), to, "{from:?}");
    }
    Ok(())
}

#[test]
fn a_door_moves_its_user_past_the_far_side() -> Result<(), String> {
    // Crystal actions_door_invisible.lua:19-23: only a player east of the door goes west.
    let row = read(json!({
        "callback": "oteryn:quest-callback/test/door",
        "axis": "x", "shift": 3, "sources": ["fixture"]
    }))?;
    let door = at(32061, 31938, -14);
    for (from, to) in [
        (at(32062, 31937, -14), at(32058, 31938, -14)),
        (at(32060, 31939, -14), at(32064, 31938, -14)),
        (at(32061, 31937, -14), at(32064, 31938, -14)),
    ] {
        assert_eq!(row.destination(door, from), Some(to), "{from:?}");
    }
    assert_eq!(row.destination(at(2, 5, -7), at(3, 5, -7)), None);
    Ok(())
}

#[test]
fn an_invalid_passage_is_refused() {
    for (field, value) in [
        ("shift", json!(0)),
        ("shift", json!(9)),
        ("axis", json!("z")),
        ("sources", json!([])),
        ("teleport", json!(true)),
    ] {
        let mut row = json!({
            "callback": "oteryn:quest-callback/test/door",
            "axis": "x", "shift": 1, "sources": ["fixture"]
        });
        row[field] = value;
        assert!(read(row).is_err(), "{field}");
    }
}

/// A row without its callback would never be read.
#[test]
fn every_row_names_a_placed_use_callback() -> Result<(), String> {
    let callbacks = world_callbacks::load()?;
    for row in rows() {
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == row.callback)
            .ok_or_else(|| format!("no callback {}", row.callback))?;
        assert_eq!(callback.trigger, Trigger::Use, "{}", row.callback);
        assert!(callback.teleport.is_some(), "{}", row.callback);
    }
    Ok(())
}
