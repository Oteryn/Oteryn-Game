use super::*;
use serde_json::{Value, json};

const FRAGRANCE: &str = "oteryn:item.tibia.i28495";

fn document() -> Value {
    let track = "oteryn:quest-progress/clock-refresh-fixture/started";
    let quest = "oteryn:quest.clock_refresh_fixture";
    json!({"schema": 1,
    "tracks": [{"writable": true, "key": track, "quest": quest, "initial": 0, "min": 0,
        "max": i64::MAX, "sources": ["the_lament_asuras/actions_fragrance.lua:3-12"]}],
    "callbacks": [{
        "key": "oteryn:quest-reward/clock-refresh-fixture/use", "quest": quest,
        "npc": "oteryn:npc.clock_refresh_fixture", "repeatable": true,
        "carried_item": FRAGRANCE, "keywords": [], "topic": 0, "next_topic": 0,
        "storage": [], "requires": [], "give": null, "outfit": null, "achievement": null,
        "take": [{"item": FRAGRANCE, "count": 1}],
        "state_ops": [{"track": track, "from": {"kind": "any"}, "effect": {"kind": "set_now"}}],
        "reply": ["Hmmmm, what an infatuating fragrance!"],
        "sources": ["the_lament_asuras/actions_fragrance.lua:3-12"]
    }]})
}

#[test]
fn a_carried_item_may_buy_the_present_second_again_and_again() -> Result<(), String> {
    let callbacks = parse(&document().to_string())?;
    assert_eq!(callbacks.len(), 1);
    assert!(clock_refresh::refreshes(&callbacks[0]));
    Ok(())
}

#[test]
fn another_free_repeatable_debit_stays_refused() {
    let variants = [
        ("take", json!([])),
        ("take", json!([{"item": FRAGRANCE, "count": 2}])),
        (
            "take",
            json!([{"item": "oteryn:item.tibia.i3031", "count": 1}]),
        ),
        ("carried_item", Value::Null),
        ("state_ops", json!([])),
        ("completes", json!(true)),
        (
            "achievement",
            json!("oteryn:achievement/natural_born_cowboy"),
        ),
    ];
    for (field, value) in variants {
        let mut data = document();
        data["callbacks"][0][field] = value;
        assert!(parse(&data.to_string()).is_err(), "{field}");
    }
    for (part, value) in [
        ("from", json!({"kind": "elapsed_at_least", "seconds": 600})),
        ("effect", json!({"kind": "add", "value": 1})),
    ] {
        let mut data = document();
        data["callbacks"][0]["state_ops"][0][part] = value;
        assert!(parse(&data.to_string()).is_err(), "{part}");
    }
}

/// The fixture row as an item that drives a living creature out.
fn driving_out() -> Value {
    let mut data = document();
    let row = &mut data["callbacks"][0];
    row["creature_target"] = json!("oteryn:creature.rat");
    row["capture_creature"] = json!(true);
    row["driven_out"] = json!({"says": "The rat has been driven out!"});
    row["magic_effects"] = json!([{"effect": "CONST_ME_HOLYAREA", "target": "creature"}]);
    row["reply"] = json!([]);
    data
}

#[test]
fn a_carried_item_may_drive_out_one_creature_after_another() -> Result<(), String> {
    let row = parse(&driving_out().to_string())?.remove(0);
    assert!(clock_refresh::refreshes(&row));
    let out = row.driven_out.as_ref().ok_or("terms")?;
    assert!(!out.summoned, "a row names a summon only on purpose");

    for (field, value) in [
        ("capture_creature", json!(false)),
        ("creature_target", Value::Null),
        ("driven_out", Value::Null),
        ("driven_out", json!({"says": ""})),
        ("driven_out", json!({"says": "x".repeat(256)})),
        ("driven_out", json!({"says": "one\ntwo"})),
    ] {
        let mut data = driving_out();
        data["callbacks"][0][field] = value.clone();
        assert!(parse(&data.to_string()).is_err(), "{field}: {value}");
    }
    // Nothing else shows an effect at a creature.
    let mut data = driving_out();
    data["callbacks"][0]["driven_out"] = Value::Null;
    data["callbacks"][0]["reply"] = json!(["Gone."]);
    assert!(parse(&data.to_string()).is_err());
    data["callbacks"][0]["magic_effects"] = json!([]);
    assert!(parse(&data.to_string()).is_ok());
    Ok(())
}

// Crystal actions_purified_soul.lua:2-16, and shulgrax_summon.lua:7-11 for the master.
#[test]
fn the_purified_soul_drives_out_a_sin_devourer_of_shulgrax() -> Result<(), String> {
    let soul = "oteryn:item.tibia.i22698";
    let rows: Vec<_> = load()?
        .into_iter()
        .filter(|row| row.carried_item.as_deref() == Some(soul))
        .collect();
    let [row] = rows.as_slice() else {
        return Err("one row for the soul".into());
    };
    assert!(clock_refresh::refreshes(row));
    assert_eq!(
        row.creature_target.as_deref(),
        Some("oteryn:creature.sin_devourer")
    );
    let out = row.driven_out.as_ref().ok_or("terms")?;
    assert_eq!(out.says, "The Sin Devourer has been driven out!");
    assert!(out.summoned);
    Ok(())
}
