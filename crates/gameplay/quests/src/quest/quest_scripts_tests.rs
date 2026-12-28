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
        ("/require/0/effect", json!(310)),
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
    assert!(tool.accepts_fluid(None) && tool.accepts_fluid(Some(5)));

    let vial = |fluid: u8| {
        let mut row = row();
        row["on"] = json!({"tool": {
            "items": ["oteryn:item.tibia.i2874"], "targets": [500], "fluid": fluid
        }});
        read(row)
    };
    let blood = vial(5)?;
    let On::Tool(tool) = &blood.on else {
        return Err("vial".into());
    };
    assert!(tool.accepts_fluid(Some(5)));
    assert!(!tool.accepts_fluid(Some(1)) && !tool.accepts_fluid(None));
    assert!(vial(0).is_err() && vial(21).is_err());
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

#[test]
fn the_other_written_forms_mean_the_same() -> TestResult {
    let mut other = row();
    other["require"] = json!([
        {"check": {"kind": "track", "track": "oteryn:quest-progress/test", "minimum": 7},
         "message": "", "effect": 0},
        {"kind": "unlocked", "lock": "cults:test/lever"},
        {"check": {"object": {"appearance": 9}}, "message": "No."}
    ]);
    other["then"][1]["only_if"] = json!([{"facing": "north"}]);
    other["then"][2]["do"] = json!([{"kind": "place", "appearance": 300, "for_ms": 0}]);
    let script = read(other.clone())?;
    let silent = &script.require[0];
    assert!(silent.message.is_none() && silent.effect.is_none());
    assert!(
        matches!(&script.require[1].check, Check::Unlocked { lock, .. } if lock == "cults:test/lever")
    );
    assert!(matches!(
        script.require[2].check,
        Check::Object { position: None, .. }
    ));
    assert!(matches!(
        script.then[2].actions[0],
        Action::Place { for_ms: None, .. }
    ));
    // A word that no field has is refused in this form as well.
    for (pointer, value) in [
        (
            "/require/0/check",
            json!({"kind": "track", "track": "oteryn:quest-progress/test", "minimum": 7, "max": 9}),
        ),
        (
            "/require/1",
            json!({"kind": "unlocked", "lock": "a", "message": "No."}),
        ),
        ("/require/1", json!({"kind": "locked", "lock": "a"})),
        (
            "/then/2/do/0",
            json!({"kind": "place", "appearance": 300, "seconds": 1}),
        ),
    ] {
        let mut wrong = other.clone();
        if let Some(field) = wrong.pointer_mut(pointer) {
            *field = value;
        }
        assert!(read(wrong).is_err(), "{pointer}");
    }
    Ok(())
}

#[test]
fn one_of_many_checks_is_enough_and_keeps_its_bounds() {
    let any = |checks: Value| {
        let mut row = swamp();
        row["require"] = json!([{"check": {"any": checks}}]);
        read(row).is_ok()
    };
    let object = json!({"object": {"appearance": 9}});
    let kind = json!({"kind": "object", "appearance": 8, "position": at(1000)});
    assert!(any(json!([object, kind])));
    assert!(!any(json!([object])));
    assert!(!any(json!([object, {"any": [object, kind]}])));
    assert!(
        !any(json!([object, {"level": {"minimum": 1}}])),
        "no player"
    );
    assert!(!any(
        json!([object, {"boss_ready": {"boss": "oteryn:boss.test"}}])
    ));
}

#[test]
fn an_area_of_tiles_needs_the_look_that_it_means() -> TestResult {
    let area = json!({"from": at(1000), "to": at(1010)});
    let mut step = swamp();
    step["on"] = json!({"creature_step": {
        "creatures": ["oteryn:creature.a"], "area": area, "appearance": 9
    }});
    let mut bare = step.clone();
    bare["on"]["creature_step"]["appearance"] = Value::Null;
    assert!(read(bare).is_err());
    let mut both = step.clone();
    both["on"]["creature_step"]["positions"] = json!([at(1000)]);
    assert!(read(both).is_err());
    let mut player = row();
    player["on"] = json!({"step": {"area": area, "appearance": 9}});
    let scripts: &'static [Script] = vec![read(step)?, read(player)?].leak();
    let index = index_of(scripts);
    assert_eq!(index.creature_step_areas.len(), 1);
    assert_eq!(index.step_areas.len(), 1);
    assert!(index.steps.is_empty() && index.creature_steps.is_empty());
    Ok(())
}

#[test]
fn a_death_a_hit_and_a_worn_item_start_scripts() -> TestResult {
    let area = json!({"from": at(1000), "to": at(1010)});
    let script = |on: Value, action: Value| {
        json!({
            "key": "oteryn:quest-script/test/start", "on": on,
            "then": [{"do": [action]}], "sources": ["fixture"]
        })
    };
    let death = json!({"death": {"creatures": ["oteryn:creature.a"]}});
    let hurt = json!({"hurt": {
        "creatures": ["oteryn:creature.a"], "area": area, "at_most_health": 49_999
    }});
    let worn = json!({"worn": {"items": ["oteryn:item.tibia.i25296"]}});
    let killers = json!({"credit": {
        "callback": "oteryn:quest-callback/test/credit", "killers": "top_party",
        "wearing": ["oteryn:item.tibia.i25296"]
    }});
    let own = json!({"credit": {"callback": "oteryn:quest-callback/test/credit"}});
    let spawn = json!({"spawn": {"creature": "oteryn:creature.b", "positions": [at(1000)]}});
    assert!(read(script(death.clone(), killers.clone()))?.asks_killers());
    assert!(read(script(hurt.clone(), killers.clone())).is_err());
    assert!(read(script(worn.clone(), killers.clone())).is_err());
    assert!(
        read(script(hurt.clone(), own.clone())).is_err(),
        "no player"
    );
    let mut two = killers;
    two["credit"]["area"] = area.clone();
    assert!(read(script(death, two)).is_err());
    let scripts: &'static [Script] =
        vec![read(script(hurt.clone(), spawn))?, read(script(worn, own))?].leak();
    let index = index_of(scripts);
    assert_eq!((index.hurts.len(), index.worn.len()), (1, 1));

    let swap = json!({"move_creatures": {
        "creatures": ["oteryn:creature.a"], "area": area, "to": at(1020),
        "health_of": {"creatures": ["oteryn:creature.b"], "area": area}, "effect": 11
    }});
    assert!(read(script(hurt.clone(), swap.clone())).is_ok());
    let mut nobody = swap;
    nobody["move_creatures"]["health_of"]["creatures"] = json!([]);
    assert!(read(script(hurt.clone(), nobody)).is_err());
    let part = |percent: u8| {
        let action = json!({"remove_creatures": {"area": area, "percent": percent}});
        read(script(hurt.clone(), action)).is_ok()
    };
    assert!(part(40) && !part(0) && !part(100));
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
    ] {
        let mut row = swamp();
        if let Some(field) = row.pointer_mut(pointer) {
            *field = value;
        }
        assert!(read(row.clone()).is_err(), "{pointer} {row}");
    }
    // Without names the script answers every creature.
    let mut anyone = swamp();
    anyone["on"]["creature_step"]["creatures"] = json!([]);
    assert!(read(anyone).is_ok());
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
                "message": "Wait {time}.", "say": "No!", "to": at(1005), "leave_effect": 3
            }],
            "then": [{"do": [{"move": {"to": {"shift": {"floors": 1}}, "effect": 11}}]}],
            "sources": ["fixture"]
        })
    };
    let script = read(portal())?;
    let every_day: &[u8] = &[];
    assert_eq!(
        script.bosses().collect::<Vec<_>>(),
        [("oteryn:boss.test", every_day)]
    );
    let on_days = |days: Value| {
        let mut row = portal();
        row["require"][0]["check"]["boss_ready"]["days"] = days;
        read(row)
    };
    assert!(on_days(json!([3, 6])).is_ok(), "Thursday and Sunday");
    for wrong in [json!([6, 3]), json!([7]), json!([0, 1, 2, 3, 4, 5, 6])] {
        assert!(on_days(wrong).is_err());
    }
    let mut on_use = portal();
    on_use["on"] = json!({"callback": "oteryn:quest-callback/test/lever"});
    assert!(read(on_use).is_err(), "a callback row has its own landing");
    let mut stays = portal();
    stays["require"][0]["to"] = Value::Null;
    assert!(read(stays).is_err(), "nobody leaves a tile");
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

#[test]
fn one_row_takes_all_draws_of_a_credit() -> TestResult {
    let mut stones = row();
    stones["then"][1]["do"][1] = json!({"credit": {
        "callback": "oteryn:quest-callback/test/stones_{1}_{2}", "dice": [2, 3]
    }});
    let script = read(stones.clone())?;
    assert_eq!(
        script.credited().collect::<Vec<_>>(),
        [
            "oteryn:quest-callback/test/stones_1_1",
            "oteryn:quest-callback/test/stones_1_2",
            "oteryn:quest-callback/test/stones_1_3",
            "oteryn:quest-callback/test/stones_2_1",
            "oteryn:quest-callback/test/stones_2_2",
            "oteryn:quest-callback/test/stones_2_3",
        ]
    );
    assert_eq!(chosen_row("stones_{1}_{2}", &[2, 3]), "stones_2_3");
    for dice in [
        json!([2]),
        json!([2, 1]),
        json!([65_000, 65_000]),
        json!([2, 3, 4]),
    ] {
        stones["then"][1]["do"][1]["credit"]["dice"] = dice;
        assert!(read(stones.clone()).is_err());
    }
    Ok(())
}

#[test]
fn the_rows_that_nothing_provides_are_named_with_their_file() -> TestResult {
    let mut script = read(row())?;
    script.file = "r4_test.json".to_owned();
    let scripts: &'static [Script] = vec![script].leak();
    let missing = missing_of(scripts, |key| key == "oteryn:quest-callback/test/lever");
    assert_eq!(
        missing,
        [MissingRow {
            file: "r4_test.json",
            script: "oteryn:quest-script/test/lever",
            row: "oteryn:quest-callback/test/credit".to_owned(),
        }]
    );
    assert!(missing_of(scripts, |_| true).is_empty());
    Ok(())
}

#[test]
fn a_creature_is_asked_for_only_where_a_script_knows_one() {
    let area = json!({"from": at(1000), "to": at(1001)});
    let with = |on: Value| {
        let mut row = row();
        row["on"] = on;
        row["require"] = json!([{"check": {"target_inside": area}}]);
        row["then"] = json!([{"do": [{"remove_target": {"effect": 3}}]}]);
        read(row)
    };
    let creature = "oteryn:creature.snake";
    assert!(with(json!({"reward": "oteryn:quest-reward/test"})).is_ok());
    assert!(with(json!({"death": {"creatures": [creature]}})).is_ok());
    assert!(with(json!({"creature_step": {"positions": [at(1000)]}})).is_ok());
    assert!(with(json!({"callback": "oteryn:quest-callback/test/lever"})).is_err());
    assert!(with(json!({"use": {"items": ["oteryn:item.tibia.i7"]}})).is_err());
}

#[test]
fn a_used_or_paid_row_starts_a_script_that_knows_its_player() {
    let with = |on: Value, check: Value| {
        let mut row = row();
        row["on"] = on;
        row["require"] = json!([
            {"check": check, "message": "No.", "face": "north", "say": "No!", "say_at": at(1000)}
        ]);
        row["then"] = json!([{"do": [
            {"feign_death": {"male": 4240, "female": 4247, "for_ms": 1000}}
        ]}]);
        read(row)
    };
    let item = "oteryn:item.tibia.i22773";
    let used = json!({"use": {"items": [item]}});
    let paid = json!({"credited": "oteryn:quest-callback/test/other"});
    let carries = json!({"carries": {"items": [item]}});
    let wears = json!({"wears": {"items": [item]}});
    assert!(with(used.clone(), carries.clone()).is_ok());
    assert!(with(used.clone(), json!({"protection_zone": {}})).is_ok());
    assert!(with(used, json!({"zone_locked": {}})).is_ok());
    let talk = json!({"reward": "oteryn:quest-reward/test"});
    assert!(with(talk, json!({"zone_locked": {}})).is_ok());
    assert!(with(paid.clone(), wears.clone()).is_ok());
    // A vocation is known at once. The Premium time has to be read first, like the bags.
    let paladins = json!({"vocation": {"any_of": ["paladin", "royal_paladin"]}});
    assert!(with(paid.clone(), paladins.clone()).is_ok());
    for refused in [json!([]), json!(["archer"]), json!(["paladin", "paladin"])] {
        assert!(with(paid.clone(), json!({"vocation": {"any_of": refused}})).is_err());
    }
    let spell = |keys: Value| json!({"knows_spell": {"any_of": keys}});
    assert!(with(paid.clone(), spell(json!(["SPELL"]))).is_ok());
    for refused in [json!([]), json!([""]), json!(["SPELL", "SPELL"])] {
        assert!(with(paid.clone(), spell(refused)).is_err());
    }
    let used = json!({"use": {"items": [item]}});
    assert!(with(used, json!({"premium": {}})).is_ok());
    assert!(with(paid.clone(), json!({"premium": {}})).is_err());
    // Nobody waits for the bags there.
    assert!(with(paid, carries).is_err());
    let death = json!({"death": {"creatures": ["oteryn:creature.snake"]}});
    assert!(with(death.clone(), wears).is_err());
    assert!(with(death.clone(), json!({"zone_locked": {}})).is_err());
    assert!(with(death, paladins).is_err());
}

#[test]
fn a_swap_lists_its_tiles_in_lines_and_shows_every_appearance() -> TestResult {
    let mut row = row();
    row["then"] = json!([{"do": [{"swap": {
        "swap": "cults-of-tibia/misguided", "for_ms": 15_000,
        "stacks": [{"items": [351]}, {"items": [351, 5263], "blocked": true}],
        "lines": [{"from": {"x": 10, "y": 20, "floor": -10}, "stacks": [0, 1]},
                  {"from": {"x": 10, "y": 21, "floor": -10}, "stacks": [1]}]
    }}]}]);
    let script = read(row.clone())?;
    assert_eq!(script.shows().collect::<Vec<_>>(), [351, 351, 5263]);
    let Action::Swap { stacks, lines, .. } = &script.then[0].actions[0] else {
        return Err("swap".into());
    };
    let tiles: Vec<_> = lines
        .iter()
        .flat_map(|line| line.tiles(stacks))
        .map(|(at, stack)| (at.x, at.y, stack.blocked))
        .collect();
    assert_eq!(tiles, [(10, 20, false), (11, 20, true), (10, 21, true)]);
    // One tile twice, a stack that is not there, and tiles past the edge of the map.
    let at =
        |x: u16, stacks: &[u16]| json!({"from": {"x": x, "y": 20, "floor": -10}, "stacks": stacks});
    for lines in [
        json!([at(10, &[0, 1]), at(11, &[0])]),
        json!([at(10, &[2])]),
        json!([at(65_535, &[0, 0])]),
        json!([]),
    ] {
        row["then"][0]["do"][0]["swap"]["lines"] = lines;
        assert!(read(row.clone()).is_err());
    }
    Ok(())
}

#[test]
fn a_tool_that_missed_starts_a_script_and_a_player_is_disguised() -> TestResult {
    let mut row = row();
    row["on"] = json!({"missed": "oteryn:quest-callback/test/mine"});
    row["require"] = json!([]);
    row["then"] = json!([
        {"do": [{"effect": {"effect": 3}}, {"disguise": {"look": 19, "for_ms": 120_000}}]},
        {"after_ms": 1000, "do": [{"undisguise": {}}]}
    ]);
    let script = read(row.clone())?;
    assert!(
        script
            .named_rows()
            .any(|key| key == "oteryn:quest-callback/test/mine")
    );
    // Nobody reads the bags for it.
    row["require"] = json!([{"check": {"carries": {"items": ["oteryn:item.tibia.i1"]}}}]);
    assert!(read(row.clone()).is_err());
    row["require"] = json!([]);
    row["then"][0]["do"][1]["disguise"]["for_ms"] = json!(0);
    assert!(read(row.clone()).is_err());
    row["then"][0]["do"][1]["disguise"]["for_ms"] = json!(1);
    row["on"] = json!({"every": {"every_ms": 1000, "near": {"from": at(1000), "to": at(1001)}}});
    assert!(read(row).is_err(), "nobody is there to be disguised");
    Ok(())
}

#[test]
fn a_worn_item_is_exchanged_and_dropped() {
    const OLD: &str = "oteryn:item.tibia.i1";
    const NEW: &str = "oteryn:item.tibia.i2";
    let with = |on: Value, action: Value| {
        let mut row = row();
        row["on"] = on;
        row["require"] = json!([]);
        row["then"] = json!([{"do": [action]}]);
        read(row)
    };
    let exchange = |from: &str, to: &str| json!({"exchange_worn": {"from": from, "to": to}});
    let lever = json!({"callback": "oteryn:quest-callback/test/lever"});
    let death = json!({"death": {"creatures": ["oteryn:creature.lloyd"]}});
    assert!(with(lever.clone(), exchange(OLD, NEW)).is_ok());
    assert!(with(lever.clone(), exchange(OLD, OLD)).is_err());
    assert!(with(lever.clone(), exchange("i1", NEW)).is_err());
    assert!(
        with(death.clone(), exchange(OLD, NEW)).is_err(),
        "no player"
    );
    let mut killers = exchange(OLD, NEW);
    killers["exchange_worn"]["killers"] = json!("top_party");
    assert!(with(death, killers.clone()).is_ok_and(|script| script.asks_killers()));
    assert!(with(lever.clone(), killers).is_err());

    let banked = |npc: &str, balance: &str| json!({"banked": {"npc": npc, "balance": balance}});
    let credit = json!({"credit": {"callback": "oteryn:quest-callback/test/deposit"}});
    let raised = with(banked("oteryn:npc.adrian", "raised"), credit.clone());
    assert!(raised.is_ok_and(|script| matches!(
        &script.on,
        On::Banked(on) if on.npc == "oteryn:npc.adrian" && on.balance == BalanceMove::Raised
    )));
    assert!(with(banked("adrian", "lowered"), credit.clone()).is_err());
    assert!(with(banked("oteryn:npc.adrian", "same"), credit).is_err());

    let after = json!({"exchanged": {"from": OLD, "to": NEW}});
    let drop = json!({"drop_worn": {"items": [NEW]}});
    assert!(with(after, drop.clone()).is_ok());
    assert!(with(lever, json!({"drop_worn": {"items": []}})).is_err());
    for (every_ms, valid) in [(999, false), (1_000, true), (10_000, true)] {
        let on = json!({"worn": {"items": [NEW], "every_ms": every_ms}});
        assert_eq!(with(on, drop.clone()).is_ok(), valid, "{every_ms}");
    }
}

#[test]
fn a_retry_time_reaches_a_player_an_area_or_the_killers() {
    let with = |on: Value, field: &str, value: Value| {
        let mut row = row();
        row["on"] = on;
        row["require"] = json!([]);
        row["then"] = json!([{"do": [{"cooldown": {
            "boss": "oteryn:boss.lloyd", "creature": "oteryn:creature.lloyd", "for_s": 72_000
        }}]}]);
        row["then"][0]["do"][0]["cooldown"][field] = value;
        read(row)
    };
    let death = json!({"death": {"creatures": ["oteryn:creature.lloyd"]}});
    let lever = json!({"callback": "oteryn:quest-callback/test/lever"});
    let area = json!({"from": at(1000), "to": at(1001)});
    let paid = with(death.clone(), "killers", json!("all"));
    assert!(paid.is_ok_and(|script| script.asks_killers()));
    assert!(with(death.clone(), "for_s", json!(1)).is_err(), "no player");
    assert!(with(lever.clone(), "area", area).is_ok());
    assert!(with(lever.clone(), "killers", json!("all")).is_err());
    assert!(with(lever.clone(), "for_s", json!(0)).is_err());
    assert!(with(lever, "for_s", json!(2_592_001)).is_err());
}

#[test]
fn embedded_scripts_resolve_all_starts_rewards_and_credit_outcomes() -> Result<(), String> {
    use crate::quest::{loader, reward_callbacks, world_callbacks};

    let state = loader::load_embedded_quest_state("script-bindings")
        .map_err(|error| format!("{error:?}"))?;
    let world = world_callbacks::resolved_callbacks(state.catalogue())?;
    let rewards = reward_callbacks::resolved_callbacks(state.catalogue())?;
    let known: BTreeSet<_> = world
        .iter()
        .map(|row| row.key.as_str())
        .chain(rewards.iter().map(|row| row.key.as_str()))
        .collect();
    for start in &mechanic_tables::get().use_starts {
        assert!(!known.contains(start.starts.as_str()), "{}", start.starts);
        assert!(!of_callback(&start.starts).is_empty(), "{}", start.starts);
        for callback in &start.callbacks {
            assert!(known.contains(callback.as_str()), "{callback}");
        }
    }
    let missing = missing_rows(|key| known.contains(key));
    assert!(missing.is_empty(), "{missing:?}");
    Ok(())
}

#[test]
fn unsafe_release_step_spawn_requires_a_creature_key() {
    let mut script = row();
    script["on"] = json!({"step":{"positions":[at(1000)],"spawn":"oteryn:item.tibia.i1"}});
    assert!(read(script.clone()).is_err());
    script["on"]["step"]["spawn"] = json!("oteryn:creature.rat");
    assert!(read(script).is_ok());
}

fn wave() -> Value {
    json!({
        "key": "oteryn:quest-script/test/wave",
        "on": {"every": {"every_ms": 2000, "near": {"from": at(1000), "to": at(1010)}}},
        "then": [{"do": [{"wave": {
            "creature": "oteryn:creature.test",
            "area": {"from": at(1000), "to": at(1010)},
            "widths": [1, 3],
            "effect": 37,
            "harm": {"element": "fire", "minimum": 1000, "maximum": 1500},
            "text": "Hit.",
            "guard": {
                "lock": "test/water",
                "uses": 6,
                "harm": {"element": "fire", "minimum": 500, "maximum": 1000}
            }
        }}]}],
        "sources": ["fixture"]
    })
}

#[test]
fn a_wave_opens_before_the_face_of_its_creature() -> TestResult {
    let script = read(wave())?;
    let [Action::Wave(wave)] = script.then[0].actions.as_slice() else {
        return Err("wave".into());
    };
    let from = Position {
        x: 100,
        y: 200,
        floor: -14,
    };
    for (look, expected) in [
        (
            Direction::North,
            [(100, 199), (99, 198), (100, 198), (101, 198)],
        ),
        (
            Direction::East,
            [(101, 200), (102, 199), (102, 200), (102, 201)],
        ),
        (
            Direction::South,
            [(100, 201), (99, 202), (100, 202), (101, 202)],
        ),
        (
            Direction::West,
            [(99, 200), (98, 199), (98, 200), (98, 201)],
        ),
    ] {
        let tiles: Vec<_> = wave
            .tiles(from, look)
            .map(|tile| (tile.x, tile.y))
            .collect();
        assert_eq!(tiles, expected, "{look:?}");
    }
    Ok(())
}

#[test]
fn a_wave_that_cannot_strike_as_written_is_refused() {
    for (field, value) in [
        ("creature", json!("oteryn:item.tibia.i1")),
        ("widths", json!([])),
        ("widths", json!([2])),
        ("widths", json!(vec![1; 15])),
        ("effect", json!(310)),
        (
            "harm",
            json!({"element": "fire", "minimum": 0, "maximum": 1}),
        ),
        ("text", json!(" ")),
        (
            "guard",
            json!({"lock": "Water", "uses": 6, "harm": {"element": "fire", "minimum": 1, "maximum": 1}}),
        ),
        (
            "guard",
            json!({"lock": "water", "uses": 0, "harm": {"element": "fire", "minimum": 1, "maximum": 1}}),
        ),
    ] {
        let mut row = wave();
        row["then"][0]["do"][0]["wave"][field] = value.clone();
        assert!(read(row).is_err(), "{field} {value}");
    }
}
