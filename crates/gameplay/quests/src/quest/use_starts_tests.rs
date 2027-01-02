//! Which scripts a plain USE starts.
use super::{UseStart, missed_start, object_start};
use serde_json::{Value, json};

fn row(value: Value) -> Result<UseStart, String> {
    let row: UseStart = serde_json::from_value(value).map_err(|error| error.to_string())?;
    row.check().map(|()| row)
}

fn mushroom() -> Value {
    json!({
        "key": "oteryn:use-start/test/mushroom", "appearances": [15704],
        "starts": "oteryn:quest-callback/test/mushroom-spores", "sources": ["fixture"]
    })
}

fn music() -> Value {
    json!({
        "key": "oteryn:use-start/test/music",
        "callbacks": ["oteryn:quest-callback/test/note-1", "oteryn:quest-callback/test/note-2"],
        "starts": "oteryn:quest-callback/test/wrong-note", "sources": ["fixture"]
    })
}

#[test]
fn an_object_starts_by_its_look_and_a_missed_row_by_its_name() -> Result<(), String> {
    let rows = [row(mushroom())?, row(music())?];
    assert_eq!(object_start(&rows, 15704), Some(rows[0].starts.as_str()));
    assert_eq!(object_start(&rows, 15705), None);
    let (first, second) = (
        "oteryn:quest-callback/test/note-1",
        "oteryn:quest-callback/test/note-2",
    );
    assert_eq!(
        missed_start(&rows, [first, second]),
        Some(rows[1].starts.as_str())
    );
    assert_eq!(
        missed_start(&rows, [first, "oteryn:quest-callback/test/other"]),
        None,
        "a row that is not named keeps its own refusal"
    );
    assert_eq!(missed_start(&rows, []), None);
    Ok(())
}

#[test]
fn a_wrong_row_is_refused() -> Result<(), String> {
    for (field, value) in [
        ("appearances", json!([0])),
        ("appearances", json!([])),
        ("callbacks", json!(["oteryn:quest-callback/test/note-1"])),
        ("starts", json!("oteryn:quest-script/test/spores")),
        ("sources", json!([])),
        ("unknown", json!(1)),
    ] {
        let mut wrong = mushroom();
        wrong[field] = value;
        assert!(row(wrong).is_err(), "{field}");
    }
    let mut own = music();
    own["starts"] = json!("oteryn:quest-callback/test/note-1");
    assert!(row(own).is_err(), "a row cannot be its own miss");
    assert!(row(music())?.shares_object(&row(music())?));
    assert!(!row(music())?.shares_object(&row(mushroom())?));
    Ok(())
}
