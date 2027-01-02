use super::*;
use serde_json::{Value, json};

const FIGHTS: &str = include_str!("world_callbacks/boss_room_fights.json");

fn fight() -> Result<Value, String> {
    let file: Value = serde_json::from_str(FIGHTS).map_err(|error| error.to_string())?;
    file["callbacks"].get(0).cloned().ok_or("no fight".into())
}

fn step_row() -> Result<Value, String> {
    let mut row = fight()?;
    row["key"] = json!("oteryn:quest-callback/test/first-pull");
    row["effects"] = json!({});
    row["reversible"] = json!(false);
    row["storage"] = json!([{
        "track": "oteryn:quest-progress/test/programme", "minimum": 0, "maximum": 0, "set": 1
    }]);
    Ok(row)
}

fn read(row: Value) -> Result<Callback, String> {
    serde_json::from_value(row).map_err(|error| error.to_string())
}

#[test]
fn the_step_is_found_in_either_order() -> Result<(), String> {
    let (first, fight) = (read(step_row()?)?, read(fight()?)?);
    for (left, right) in [(&first, &fight), (&fight, &first)] {
        assert_eq!(step(left, right).map(|row| &row.key), Some(&first.key));
    }
    assert!(frees_lever(&first, [&first, &fight]));
    assert!(!frees_lever(&fight, [&first, &fight]));
    assert!(!frees_lever(&first, [&first]));
    Ok(())
}

#[test]
fn rows_that_could_both_answer_are_no_pair() -> Result<(), String> {
    let fight = read(fight()?)?;
    let stage = |field: &str, value: Value| -> Result<Value, String> {
        let mut row = step_row()?;
        row["storage"][0][field] = value;
        Ok(row)
    };
    let changed = |field: &str, value: Value| -> Result<Value, String> {
        let mut row = step_row()?;
        row[field] = value;
        Ok(row)
    };
    for row in [
        // The stage stays open after the commit.
        stage("set", json!(0))?,
        stage("read_only", json!(true))?,
        stage("increment", json!(true))?,
        changed("storage", json!([]))?,
        changed("trigger", json!("step_in"))?,
        changed("quest", json!("oteryn:quest-of-another"))?,
        changed("lever", Value::Null)?,
    ] {
        let text = row.to_string();
        assert!(step(&read(row)?, &fight).is_none(), "{text}");
    }
    assert!(step(&fight, &fight).is_none());
    Ok(())
}
