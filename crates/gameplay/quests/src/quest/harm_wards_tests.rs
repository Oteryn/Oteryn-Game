//! Who gets through the ward of an Asura.
use super::{Bearer, HarmWard};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const FRAGRANCE: &str = "oteryn:quest-progress/quest/u11_80/the_secret_library/asuras/fragrance";

fn row(value: Value) -> Result<HarmWard, String> {
    let row: HarmWard = serde_json::from_value(value).map_err(|error| error.to_string())?;
    row.check().map(|()| row)
}

/// Crystal creaturescripts_asuras_mechanic.lua:1-32.
fn diamond_blossom() -> Value {
    json!({
        "key": "oteryn:harm-ward/secret-library/diamond-blossom",
        "creature": "oteryn:creature.the_diamond_blossom",
        "worn": ["oteryn:item.tibia.i3566", "oteryn:item.tibia.i3379"],
        "sources": ["fixture"]
    })
}

/// Crystal creaturescripts_asuras_mechanic.lua:38-41, actions_fragrance.lua:3-12.
fn lily_of_night() -> Value {
    json!({
        "key": "oteryn:harm-ward/secret-library/lily-of-night",
        "creature": "oteryn:creature.the_lily_of_night",
        "timer": {"track": FRAGRANCE, "lasts_s": 600},
        "sources": ["fixture"]
    })
}

#[test]
fn red_armour_opens_the_ward_of_the_diamond_blossom() -> Result<(), String> {
    let ward = row(diamond_blossom())?;
    let tracks = BTreeMap::new();
    let lets = |worn: &[&str]| {
        ward.lets(Bearer {
            worn,
            tracks: &tracks,
            clock_s: Some(1_000),
        })
    };
    assert!(!lets(&[]));
    assert!(!lets(&["oteryn:item.tibia.i3381"]));
    assert!(lets(&[
        "oteryn:item.tibia.i3381",
        "oteryn:item.tibia.i3379"
    ]));
    Ok(())
}

#[test]
fn the_fragrance_opens_the_ward_for_ten_minutes() -> Result<(), String> {
    let ward = row(lily_of_night())?;
    let lets = |began: Option<i64>, clock_s| {
        let tracks: BTreeMap<String, i64> = began
            .map(|began| (FRAGRANCE.to_owned(), began))
            .into_iter()
            .collect();
        ward.lets(Bearer {
            worn: &["oteryn:item.tibia.i3379"],
            tracks: &tracks,
            clock_s,
        })
    };
    assert!(!lets(None, Some(100)));
    assert!(!lets(Some(0), Some(100)), "never used");
    assert!(lets(Some(1_000), Some(1_000)));
    assert!(lets(Some(1_000), Some(1_599)));
    assert!(!lets(Some(1_000), Some(1_600)));
    assert!(!lets(Some(1_000), None), "without a clock nobody passes");
    Ok(())
}

#[test]
fn a_wrong_ward_is_refused() {
    let changed = |field: &str, value: Value| {
        let mut ward = diamond_blossom();
        ward[field] = value;
        row(ward)
    };
    assert!(row(diamond_blossom()).is_ok());
    assert!(changed("worn", json!([])).is_err(), "neither of the two");
    assert!(
        changed("timer", json!({"track": FRAGRANCE, "lasts_s": 600})).is_err(),
        "both of them"
    );
    assert!(changed("worn", json!(["oteryn:creature.rat"])).is_err());
    assert!(changed("creature", json!("oteryn:item.tibia.i3379")).is_err());
    assert!(changed("sources", json!([])).is_err());
    let mut endless = lily_of_night();
    endless["timer"]["lasts_s"] = json!(0);
    assert!(row(endless).is_err());
}
