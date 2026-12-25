use super::{parse, phase, validate_registry};
use serde_json::{Value, json};

fn row(key: &str, trigger: &str) -> Value {
    let at = json!({"x": 100, "y": 100, "floor": -7});
    json!({
        "key": key,
        "quest": "oteryn:quest.t15_puzzles",
        "trigger": trigger,
        "selector": {
            "position": at.clone(),
            "native": {"position": at, "appearance": 1629, "ordinal": 1}
        },
        "lever": null,
        "reversible": false,
        "passages": [],
        "teleport": null,
        "storage": [],
        "offerings": [],
        "return_on_failure": trigger == "step_in",
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/forgotten_knowledge/actions_plant.lua:1-2"]
    })
}

fn accepted(rows: &[Value]) -> bool {
    parse(&json!({"schema": 1, "callbacks": rows}).to_string()).is_ok()
}

fn step(effects: Value) -> Value {
    let mut step = row("oteryn:quest-callback/t15/step", "step_in");
    step["teleport"] = json!({"x": 120, "y": 100, "floor": -7});
    step["effects"] = effects;
    step
}

fn swap(duration_ms: u32, items: Value) -> Value {
    json!({"swap": "t15/bloom", "duration_ms": duration_ms, "tiles": [
        {"position": {"x": 101, "y": 100, "floor": -7}, "items": items}
    ]})
}

#[test]
fn puzzle_effects_are_admitted_and_bounded() {
    let eject = json!({
        "minimum": {"x": 90, "y": 90, "floor": -7},
        "maximum": {"x": 110, "y": 110, "floor": -7},
        "destination": {"x": 120, "y": 100, "floor": -7}
    });
    assert!(accepted(&[step(json!({
        "timed_swap": swap(60_000, json!([775, 11108])),
        "timed_swap_close": "t15/other",
        "requires_swap": "t15/gate",
        "requires_form": 1629,
        "eject_players": eject.clone()
    }))]));
    assert!(!accepted(&[step(
        json!({"timed_swap": swap(999, json!([775]))})
    )]));
    assert!(!accepted(&[step(
        json!({"timed_swap": swap(3_600_001, json!([775]))})
    )]));
    assert!(!accepted(&[step(
        json!({"timed_swap": swap(1_000, json!([]))})
    )]));
    assert!(!accepted(&[step(json!({"requires_swap": "Bad Name"}))]));
    assert!(!accepted(&[step(json!({"reset_to": 1630}))]));
    let mut inside = eject;
    inside["destination"] = json!({"x": 100, "y": 100, "floor": -7});
    assert!(!accepted(&[step(json!({"eject_players": inside}))]));
}

#[test]
fn storage_branches_share_a_selector_only_when_declared_and_disjoint() -> Result<(), String> {
    let branch = |key: &str, minimum: i64, maximum: i64, declared: bool| {
        let mut row = row(key, "use");
        row["storage"] = json!([{"track": "oteryn:quest-progress/t15/stage",
            "minimum": minimum, "maximum": maximum, "set": 1}]);
        if declared {
            row["effects"] = json!({"storage_branch": true});
        }
        row
    };
    let pair = |declared, minimum| {
        [
            branch("oteryn:quest-callback/t15/right", 0, 0, declared),
            branch("oteryn:quest-callback/t15/wrong", minimum, 4, declared),
        ]
    };
    // The dispatcher chooses between the rows of one source only when they are exclusive.
    let exclusive = |declared| -> Result<bool, String> {
        let rows = json!({"schema": 1, "callbacks": pair(declared, 1)});
        let rows = parse(&rows.to_string())?;
        Ok(phase::exclusive(&rows[0], &rows[1]))
    };
    assert!(exclusive(true)?);
    assert!(!exclusive(false)?);
    // One document may hold both rows; the registry refuses two that can match the same stage.
    let registered = |minimum| -> Result<Result<(), String>, String> {
        let rows = json!({"schema": 1, "callbacks": pair(true, minimum)});
        Ok(validate_registry(&parse(&rows.to_string())?))
    };
    registered(1)??;
    assert!(registered(0)?.is_err_and(|error| error.contains("duplicate callback selector")));
    Ok(())
}

#[test]
fn a_credit_radius_raises_storage_only_and_forms_part_the_rows_of_one_source() -> Result<(), String>
{
    let pump = |key: &str, form: u16| {
        let mut row = row(key, "use");
        row["storage"] = json!([{"track": "oteryn:quest-progress/t15/stage",
            "minimum": 0, "maximum": 1, "set": 1, "at_least": true}]);
        row["effects"] = json!({"credit_radius": 5, "requires_form": form});
        row
    };
    let whole = pump("oteryn:quest-callback/t15/pump", 1629);
    assert!(accepted(std::slice::from_ref(&whole)));
    let with = |field: &str, value: Value| {
        let mut row = whole.clone();
        row[field] = value;
        accepted(&[row])
    };
    assert!(!with("effects", json!({"credit_radius": 0})));
    assert!(!with("effects", json!({"credit_radius": 9})));
    assert!(!with("experience", json!(10)));
    assert!(!with("storage", json!([])));
    assert!(!with(
        "storage",
        json!([{"track": "oteryn:quest-progress/t15/stage", "minimum": 0, "maximum": 1, "set": 1}])
    ));
    let registered = |form| {
        let broken = pump("oteryn:quest-callback/t15/broken-pump", form);
        let rows = json!({"schema": 1, "callbacks": [whole.clone(), broken]});
        parse(&rows.to_string()).map(|rows| validate_registry(&rows))
    };
    registered(1630)??;
    assert!(registered(1629)?.is_err());
    Ok(())
}
