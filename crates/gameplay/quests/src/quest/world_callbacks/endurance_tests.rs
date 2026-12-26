use super::{Position, parse, validate_registry};
use serde_json::{Value, json};

const TRACK: &str = "oteryn:quest-progress/quest/u11_40/cults_of_tibia/barkless/tar";

fn row(key: &str, (x, y): (u16, u16)) -> Value {
    let at = json!({"x": x, "y": y, "floor": -8});
    json!({
        "key": key,
        "quest": "oteryn:quest.cults_of_tibia_quest",
        "trigger": "step_in",
        "selector": {
            "position": at.clone(),
            "native": {"position": at, "appearance": 1857, "ordinal": 0}
        },
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [], "offerings": [], "return_on_failure": false,
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/cults_of_tibia/movements_tar.lua:1-128"]
    })
}

/// Crystal movements_tar.lua:4-8,52-60: enter at (32748, 31489), 90 seconds inside.
fn enter() -> Value {
    let mut enter = row(
        "oteryn:quest-callback/cults_of_tibia/barkless_tar_enter",
        (32748, 31489),
    );
    enter["step_requirements"] =
        json!({"previous_positions": [{"x": 32748, "y": 31488, "floor": -8}]});
    enter["success_message"] = json!("As you enter the tar pits, you feel the heat.");
    enter["effects"] = json!({"endurance": {
        "trial": "cults-of-tibia/tar",
        "areas": [{"minimum": {"x": 32737, "y": 31489, "floor": -8},
            "maximum": {"x": 32761, "y": 31512, "floor": -8}}],
        "seconds": 90,
        "effect": 16,
        "messages": [
            {"at_seconds": 30, "text": "Your body is heating up."},
            {"at_seconds": 60, "text": "Your body is heating up."},
            {"at_seconds": 90, "text": "The heat is now unbearable."}
        ]
    }});
    enter
}

/// Crystal movements_tar.lua:101-104: the first tile takes a passed trial.
fn first_tile() -> Value {
    let mut tile = row(
        "oteryn:quest-callback/cults_of_tibia/barkless_tar_wash",
        (32750, 31508),
    );
    tile["storage"] = json!([{"track": TRACK, "minimum": 0, "maximum": 1, "set": 2}]);
    tile["effects"] = json!({"requires_endurance": "cults-of-tibia/tar"});
    tile
}

fn loaded(rows: &[Value]) -> Result<Vec<super::Callback>, String> {
    let rows = parse(&json!({"schema": 1, "callbacks": rows}).to_string())?;
    validate_registry(&rows)?;
    Ok(rows)
}

#[test]
fn a_tar_trial_starts_at_its_edge_and_opens_its_first_tile() -> Result<(), String> {
    let rows = loaded(&[enter(), first_tile()])?;
    let trial = rows[0].effects.endurance.as_ref().ok_or("trial")?;
    let at = |x, y, floor| Position { x, y, floor };
    assert!(trial.contains(at(32737, 31489, -8)) && trial.contains(at(32761, 31512, -8)));
    assert!(!trial.contains(at(32748, 31488, -8)));
    assert!(!trial.contains(at(32748, 31500, -9)));
    assert!(!rows[0].requires_durable_commit());
    // Nothing can pass a trial that no row starts.
    assert!(loaded(&[first_tile()]).is_err_and(|error| error.contains("starts its trial")));
    Ok(())
}

#[test]
fn a_wrong_trial_is_refused() {
    for (field, value) in [
        ("trial", json!("Bad Name")),
        ("areas", json!([])),
        ("seconds", json!(91)),
        ("seconds", json!(60)),
        ("seconds", json!(602)),
        ("effect", json!(0)),
        ("messages", json!([{"at_seconds": 31, "text": "odd"}])),
    ] {
        let mut wrong = enter();
        wrong["effects"]["endurance"][field] = value;
        assert!(loaded(&[wrong, first_tile()]).is_err(), "{field}");
    }
    let mut without_write = first_tile();
    without_write["storage"] = json!([]);
    assert!(loaded(&[enter(), without_write]).is_err());
}
