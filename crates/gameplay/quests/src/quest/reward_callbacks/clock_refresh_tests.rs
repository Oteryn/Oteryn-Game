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
