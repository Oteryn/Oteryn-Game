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

/// A script that a creature starts.
fn swamp() -> Value {
    json!({
        "key": "oteryn:quest-script/test/swamp",
        "on": {"creature_step": {
            "creatures": ["oteryn:creature.a"], "positions": [at(1000)], "appearance": 9
        }},
        "require": [{"check": {"roll": {"from": 1, "to": 5, "of": 100}}}],
        "then": [{"do": [
            {"credit": {"callback": "oteryn:quest-callback/test/credit", "behind": true}},
            {"become": {"creatures": ["oteryn:creature.a"], "to": "oteryn:creature.b",
                        "area": {"from": at(1000), "to": at(1001)}, "health": "keep"}},
            {"effect": {"effect": 3}}
        ]}],
        "sources": ["fixture"]
    })
}

#[test]
fn a_script_without_a_player_asks_and_reaches_no_player_of_its_own() {
    assert!(read(swamp()).is_ok());
    let mut fence = swamp();
    fence["then"][0]["do"] = json!([{"send_back": {"effect": 11}}]);
    assert!(read(fence.clone()).is_ok());
    fence["on"] = json!({"step": {"positions": [at(1000)]}});
    assert!(
        read(fence).is_err(),
        "a player is refused with a landing instead"
    );
    let death = json!({"death": {"creatures": ["oteryn:creature.a"]}});
    let every = json!({"every": {"every_ms": 1000, "near": {"from": at(1000), "to": at(1001)}}});
    for (pointer, value) in [
        ("/require/0", json!({"check": {"level": {"minimum": 1}}})),
        ("/require/0", json!({"check": {"facing": "north"}})),
        (
            "/require/0",
            json!({"check": {"roll": {"from": 1, "to": 1, "of": 2}}, "message": "No."}),
        ),
        (
            "/require/0",
            json!({"check": {"unlocked": {"lock": "a", "scope": "player"}}}),
        ),
        ("/require/0/check/roll/to", json!(101)),
        ("/then/0/do/2", json!({"message": {"text": "Nobody."}})),
        (
            "/then/0/do/2",
            json!({"move": {"to": {"position": at(1000)}}}),
        ),
        ("/then/0/do/1/become/to", json!("oteryn:creature.a")),
        ("/then/0/do/2", json!({"send_back": {"effect": 0}})),
        // Only a creature that walks leaves a tile behind.
        ("/on", death),
        ("/on", every.clone()),
        ("/on/creature_step/creatures", json!([])),
    ] {
        let mut row = swamp();
        if let Some(field) = row.pointer_mut(pointer) {
            *field = value;
        }
        assert!(read(row.clone()).is_err(), "{pointer} {row}");
    }
    let mut row = swamp();
    row["on"] = every;
    row["then"][0]["do"] = json!([{"effect": {"effect": 3, "positions": [at(1000)]}}]);
    assert!(read(row.clone()).is_ok());
    row["then"][0]["do"] = json!([{"effect": {"effect": 3}}]);
    assert!(read(row).is_err(), "a clock has no tile");
}

#[test]
fn a_portal_refuses_with_a_landing_and_moves_the_player() -> TestResult {
    let portal = || {
        json!({
            "key": "oteryn:quest-script/test/portal",
            "on": {"step": {"positions": [at(1000)]}},
            "require": [{
                "check": {"boss_ready": {"boss": "oteryn:boss.test"}},
                "message": "Wait {time}.", "say": "No!", "to": at(1005)
            }],
            "then": [{"do": [{"move": {"to": {"shift": {"floors": 1}}, "effect": 11}}]}],
            "sources": ["fixture"]
        })
    };
    let script = read(portal())?;
    assert_eq!(script.bosses().collect::<Vec<_>>(), ["oteryn:boss.test"]);
    let mut on_use = portal();
    on_use["on"] = json!({"callback": "oteryn:quest-callback/test/lever"});
    assert!(read(on_use).is_err(), "a callback row has its own landing");
    let mut late = portal();
    late["then"][0]["only_if"] = json!([{"check": {"boss_ready": {"boss": "oteryn:boss.test"}}}]);
    assert!(read(late).is_err(), "a step never waits for a stored value");
    let mut still = portal();
    still["then"][0]["do"][0]["move"]["to"]["shift"]["floors"] = json!(0);
    assert!(read(still).is_err());

    let here = Position {
        x: 1000,
        y: 1000,
        floor: -7,
    };
    let up = Landing::Shift {
        x: -1,
        y: 0,
        floors: 1,
    };
    let to = Position {
        x: 999,
        y: 1000,
        floor: -6,
    };
    assert_eq!(up.resolve(here), Some(to));
    assert_eq!(up.resolve(Position { x: 0, ..here }), None);
    Ok(())
}

#[test]
fn the_index_finds_creatures_by_tile_and_kind() -> TestResult {
    let mut death = swamp();
    death["on"] = json!({"death": {"creatures": ["oteryn:creature.a", "oteryn:creature.b"]}});
    death["then"][0]["do"] = json!([{"place": {"appearance": 300, "for_ms": 60000}}]);
    let mut reward = row();
    reward["on"] = json!({"reward": "oteryn:quest-reward/test/flute"});
    let scripts: &'static [Script] = vec![read(swamp())?, read(death)?, read(reward)?].leak();
    let index = index_of(scripts);
    assert_eq!(index.creature_steps.len(), 1);
    assert_eq!(index.deaths.len(), 2);
    assert_eq!(index.callbacks["oteryn:quest-reward/test/flute"].len(), 1);
    assert!(index.steps.is_empty() && index.every.is_empty());
    Ok(())
}
