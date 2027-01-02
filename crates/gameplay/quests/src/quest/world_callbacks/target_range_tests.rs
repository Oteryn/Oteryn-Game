use super::{parse, validate_registry};
use serde_json::{Value, json};

const SHOTS: &str = "oteryn:quest-progress/quest/u9_60/bigfoots_burden/shooting";
const LINE: &str = "oteryn:quest-progress/quest/u9_60/bigfoots_burden/quest_line";

fn row(key: &str, trigger: &str, (y, appearance): (u16, u16)) -> Value {
    let at = json!({"x": 32751, "y": y, "floor": -10});
    json!({
        "key": format!("oteryn:quest-callback/bigfoot/{key}"),
        "quest": "oteryn:quest.bigfoot_s_burden_quest",
        "trigger": trigger,
        "selector": {
            "position": at.clone(),
            "native": {"position": at, "appearance": appearance, "ordinal": 0}
        },
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [], "offerings": [], "return_on_failure": false,
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/bigfoot_burden/actions_shooting.lua:1-41"]
    })
}

/// Crystal movements_task_shooting.lua:24,27-31,48-49: the first lane and its target.
fn lane() -> Value {
    let mut lane = row("lane-1", "step_in", (31789, 1857));
    lane["effects"] = json!({"target_range": {
        "position": {"x": 32751, "y": 31784, "floor": -10}, "every_seconds": 4
    }});
    lane
}

/// Crystal actions_shooting.lua:9-26: a dummy counts, an innocent target starts over.
fn shot(key: &str, target: u16, storage: &Value) -> Value {
    let mut shot = row(key, "use", (31788, 15709));
    shot["storage"] = storage.clone();
    shot["effects"] = json!({"target_hit": {
        "position": {"x": 32751, "y": 31784, "floor": -10}, "appearance": target
    }});
    shot
}

fn cannon() -> [Value; 3] {
    [
        lane(),
        shot(
            "hit-1",
            15710,
            &json!([{"track": LINE, "minimum": 13, "maximum": 13, "set": 13},
                {"track": SHOTS, "minimum": 0, "maximum": 0, "set": 1}]),
        ),
        shot(
            "wrong-1",
            15711,
            &json!([{"track": SHOTS, "minimum": 0, "maximum": 4, "set": 0}]),
        ),
    ]
}

fn loaded(rows: &[Value]) -> Result<Vec<super::Callback>, String> {
    let rows = parse(&json!({"schema": 1, "callbacks": rows}).to_string())?;
    validate_registry(&rows)?;
    Ok(rows)
}

#[test]
fn a_cannon_has_one_row_for_each_target() -> Result<(), String> {
    let rows = loaded(&cannon())?;
    assert_eq!(
        rows[0].effects.target_range.map(|lane| lane.every_seconds),
        Some(4)
    );
    assert_eq!(
        rows[1].effects.target_hit.map(|hit| hit.appearance),
        Some(15710)
    );
    Ok(())
}

#[test]
fn a_wrong_lane_or_target_is_refused() {
    let [lane, hit, wrong] = cannon();
    assert!(loaded(&[hit.clone(), wrong]).is_err());
    let mut other = hit.clone();
    other["effects"]["target_hit"]["appearance"] = json!(15709);
    assert!(loaded(&[lane.clone(), other]).is_err());
    let mut instant = lane;
    instant["effects"]["target_range"]["every_seconds"] = json!(0);
    assert!(loaded(&[instant, hit]).is_err());
}
