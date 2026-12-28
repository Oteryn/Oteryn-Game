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
    // Leaving a plate may drop a bridge and move off whoever stands on it. It opens no swap.
    let mut leave = row("oteryn:quest-callback/t15/leave", "step_out");
    leave["passages"] = json!([
        {"position": {"x": 101, "y": 100, "floor": -7}, "appearance": 21477, "replacement": 1771}
    ]);
    leave["effects"] = json!({"eject_players": eject.clone()});
    assert!(accepted(&[leave.clone()]));
    // Crystal's Hellgate lever sends the monsters on the bridge away as well.
    leave["effects"]["eject_players"]["creatures"] = json!(true);
    assert!(accepted(&[leave.clone()]));
    leave["effects"]["timed_swap"] = swap(60_000, json!([775]));
    assert!(!accepted(&[leave]));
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

#[test]
fn a_gathering_needs_a_station_for_every_player_and_credits_storage_only() {
    let position = |x: u16| json!({"x": x, "y": 100, "floor": -7});
    let mut gate = row("oteryn:quest-callback/t15/gathering", "step_in");
    gate["return_on_failure"] = json!(false);
    gate["storage"] = json!([
        {"track": "oteryn:quest-progress/t15/mission",
            "minimum": 3, "maximum": 5, "set": 3, "preserve": true},
        {"track": "oteryn:quest-progress/t15/stage",
            "minimum": 0, "maximum": 1, "set": 1, "at_least": true}
    ]);
    gate["effects"] = json!({"gathering": {
        "stations": [{"from": position(100), "to": position(110)},
            {"from": position(105), "to": position(111)}],
        "carries": "oteryn:item.tibia.i8225", "effect": 11}});
    assert!(accepted(std::slice::from_ref(&gate)));
    let with = |change: &dyn Fn(&mut Value)| {
        let mut row = gate.clone();
        change(&mut row);
        accepted(&[row])
    };
    assert!(!with(&|row| row["trigger"] = json!("use")));
    assert!(!with(&|row| row["storage"] = json!([])));
    assert!(!with(&|row| row["experience"] = json!(5)));
    let stations = |row: &mut Value, stations| row["effects"]["gathering"]["stations"] = stations;
    let at = |from: u16, to: u16| json!({"from": position(from), "to": position(to)});
    assert!(!with(&|row| stations(row, json!([at(100, 110)]))));
    assert!(!with(&|row| stations(
        row,
        json!([at(105, 110), at(100, 111)])
    )));
    assert!(!with(&|row| stations(
        row,
        json!([at(100, 110), at(100, 111)])
    )));
    assert!(!with(&|row| stations(
        row,
        json!([at(100, 105), at(105, 111)])
    )));
}

#[test]
fn a_fuse_item_burns_for_a_bounded_time_and_its_rooms_credit_storage_only() -> Result<(), String> {
    let position = |x: u16, y: u16| json!({"x": x, "y": y, "floor": -7});
    let mut lever = row("oteryn:quest-callback/t16/lever", "use");
    lever["storage"] = json!([{"track": "oteryn:quest-progress/t16/growth",
        "minimum": 1, "maximum": 1, "set": 1, "preserve": true}]);
    lever["effects"] = json!({"fuse": {"item": 27492, "lit": 27491, "position": position(90, 90),
        "burn_ms": 120_000, "lit_ms": 2_000, "radius": 6, "effect": 7,
        "lit_text": "Tsssss...!", "blast_text": "KABOOM!!"}});
    assert!(accepted(std::slice::from_ref(&lever)));
    let mut forever = lever.clone();
    forever["effects"]["fuse"]["burn_ms"] = json!(3_600_000);
    assert!(!accepted(&[forever]));

    let mut room = row("oteryn:quest-callback/t16/room", "step_in");
    room["return_on_failure"] = json!(false);
    room["storage"] = json!([
        {"track": "oteryn:quest-progress/t16/first",
            "minimum": 0, "maximum": 0, "set": 1, "at_least": true},
        {"track": "oteryn:quest-progress/t16/count",
            "minimum": 0, "maximum": 4, "set": 1, "increment": true}
    ]);
    room["effects"] = json!({"blast_room": {
        "fuse": "oteryn:quest-callback/t16/lever", "to": position(110, 108)}});
    assert!(accepted(std::slice::from_ref(&room)));
    let callback: super::Callback =
        serde_json::from_value(room.clone()).map_err(|error| error.to_string())?;
    let blast = callback.effects.blast_room.as_ref().ok_or("room")?;
    let native = callback.selector.native.as_ref().ok_or("native")?.position;
    assert!(blast.contains(&callback, native));
    assert!(blast.contains(&callback, blast.to));
    assert!(!blast.contains(
        &callback,
        super::Position {
            x: blast.to.x + 1,
            ..blast.to
        }
    ));
    assert!(!blast.contains(
        &callback,
        super::Position {
            floor: -13,
            ..native
        }
    ));
    let mut paid = room.clone();
    paid["experience"] = json!(10);
    assert!(!accepted(&[paid]));
    let mut inside_out = room;
    inside_out["effects"]["blast_room"]["to"] = position(1, 1);
    assert!(!accepted(&[inside_out]));
    Ok(())
}

#[test]
fn a_staged_death_happens_once_because_its_row_leaves_its_own_stage() {
    let mut ice = row("oteryn:quest-callback/t16/ice", "step_in");
    ice["storage"] = json!([{"track": "oteryn:quest-progress/t16/ice",
        "minimum": 2, "maximum": 2, "set": 3}]);
    ice["effects"] = json!({"staged_death": {"corpse": 4240, "corpse_ms": 300_000,
        "lines": ["You were killed by something evil and others."]}});
    assert!(accepted(std::slice::from_ref(&ice)));
    let mut again = ice.clone();
    again["storage"][0]["maximum"] = json!(3);
    assert!(!accepted(&[again]));
    let mut silent = ice.clone();
    silent["effects"]["staged_death"]["lines"] = json!([]);
    assert!(!accepted(&[silent]));
    let mut used = ice;
    used["trigger"] = json!("use");
    assert!(!accepted(&[used]));
}
