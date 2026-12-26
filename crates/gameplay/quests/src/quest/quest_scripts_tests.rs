use super::*;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn at(x: u16) -> Value {
    json!({"x": x, "y": 1000, "floor": -7})
}

fn row() -> Value {
    json!({
        "key": "oteryn:quest-script/test/lever",
        "on": {"callback": "oteryn:quest-callback/test/lever"},
        "require": [
            {"check": {"track": {"track": "oteryn:quest-progress/test", "minimum": 7}},
             "message": "First.", "effect": 3},
            {"check": {"timer": {"track": "oteryn:quest-progress/test/at", "after_s": 60}},
             "message": "Second."},
            {"check": {"unlocked": {"lock": "test/lever"}}, "message": "Third."}
        ],
        "then": [
            {"do": [
                {"lock": {"lock": "test/lever", "for_ms": 30000}},
                {"transform": {"positions": [at(1000)], "from": 100, "to": 200}},
                {"message": {"text": "One."}},
                {"message": {"text": "Two."}}
            ]},
            {"after_ms": 2000,
             "only_if": [{"check": {"inside": {"from": at(1000), "to": at(1001)}}}],
             "otherwise": "cancel",
             "do": [{"harm_percent": {"element": "fire", "percent": 25}},
                    {"credit": {"callback": "oteryn:quest-callback/test/credit"}}]},
            {"after_ms": 30000,
             "do": [{"transform": {"positions": [at(1000)], "from": 200, "to": 100}},
                    {"place": {"appearance": 300, "for_ms": 1000}}]}
        ],
        "sources": ["fixture"]
    })
}

fn read(row: Value) -> Result<Script, String> {
    let script: Script = serde_json::from_value(row).map_err(|error| error.to_string())?;
    script.check()?;
    Ok(script)
}

#[test]
fn a_script_reads_its_conditions_steps_and_locks() -> TestResult {
    let script = read(row())?;
    assert!(script.is_delayed());
    assert_eq!(
        script.first_locks().collect::<Vec<_>>(),
        [("test/lever", LockScope::Shared, 30_000)]
    );
    assert_eq!(script.shows().collect::<Vec<_>>(), [200, 100, 300]);
    assert_eq!(script.then[1].otherwise, Otherwise::Cancel);
    assert_eq!(script.then[2].otherwise, Otherwise::Skip);
    Ok(())
}

#[test]
fn a_script_that_cannot_run_as_written_is_refused() {
    let changed = |pointer: &str, value: Value| {
        let mut row = row();
        if let Some(field) = row.pointer_mut(pointer) {
            *field = value;
        }
        row
    };
    for (pointer, value) in [
        ("/on", json!({"callback": "oteryn:quest-reward/test"})),
        ("/on", json!({"tool": {"items": ["oteryn:item.tibia.i7"]}})),
        ("/on", json!({"step": {"positions": []}})),
        ("/require/0/check/track/minimum", Value::Null),
        ("/require/0/message", json!("")),
        ("/require/0/effect", json!(0)),
        ("/require/2/check/unlocked/lock", json!("Test Lever")),
        // The steps run in the order of their times.
        ("/then/1/after_ms", json!(40_000)),
        ("/then/2/after_ms", json!(3_600_001)),
        ("/then/0/do", json!([])),
        ("/then/1/do/0/harm_percent/percent", json!(101)),
        // One trigger pays one row once.
        (
            "/then/0/do/2",
            json!({"credit": {"callback": "oteryn:quest-callback/test/credit"}}),
        ),
        (
            "/then/1/do/1/credit/callback",
            json!("oteryn:quest-callback/test/lever"),
        ),
        ("/then/1/only_if/0/check/inside/from/x", json!(1002)),
        ("/sources", json!([])),
    ] {
        assert!(read(changed(pointer, value)).is_err(), "{pointer}");
    }
    let mut unknown = row();
    unknown["then"][0]["when"] = json!(1);
    assert!(read(unknown).is_err());
}

#[test]
fn an_item_answers_only_the_objects_of_its_row() -> TestResult {
    let mut flute = row();
    flute["on"] = json!({"tool": {
        "items": ["oteryn:item.tibia.i22254"],
        "targets": [500],
        "area": {"from": at(1000), "to": at(1010)}
    }});
    let script = read(flute)?;
    let On::Tool(tool) = &script.on else {
        return Err("tool".into());
    };
    let near = Position {
        x: 1005,
        y: 1000,
        floor: -7,
    };
    let below = Position { floor: -8, ..near };
    assert!(tool.takes("oteryn:item.tibia.i22254", near, 500));
    assert!(!tool.takes("oteryn:item.tibia.i22255", near, 500));
    assert!(!tool.takes("oteryn:item.tibia.i22254", near, 501));
    assert!(!tool.takes("oteryn:item.tibia.i22254", below, 500));
    Ok(())
}

#[test]
fn the_index_finds_scripts_by_what_starts_them() -> TestResult {
    let mut step = row();
    step["key"] = json!("oteryn:quest-script/test/step");
    step["on"] = json!({"step": {"positions": [at(1000), at(1001)], "appearance": 9}});
    let scripts: &'static [Script] = vec![read(row())?, read(step)?].leak();
    let index = index_of(scripts);
    assert_eq!(index.callbacks["oteryn:quest-callback/test/lever"].len(), 1);
    assert_eq!(index.steps.len(), 2);
    assert!(index.tools.is_empty());
    assert!(index.credited.contains("oteryn:quest-callback/test/credit"));
    Ok(())
}
