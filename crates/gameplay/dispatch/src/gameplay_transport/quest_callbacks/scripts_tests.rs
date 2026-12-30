use super::*;
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::foundation::WorldId;
use crate::gameplay_transport::actor_spell::tests::{FACTS, runtime_with_player};
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::boot::tests::{DOOR_AT, door_key, door_world};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::RewardScripts;
use oteryn_simulation_determinism::SemanticTimeMicros;
use serde_json::json;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ROW: &str = "oteryn:quest-callback/test/lever";

fn script() -> Result<&'static Script, serde_json::Error> {
    let script: Script = serde_json::from_value(json!({
        "key": "oteryn:quest-script/test/lever",
        "on": {"callback": ROW},
        "require": [{"check": {"unlocked": {"lock": "test"}}}],
        "then": [
            {"do": [{"lock": {"lock": "test", "for_ms": 1000}}]},
            {"after_ms": 500, "do": [{"message": {"text": "Later."}}]}
        ],
        "sources": ["fixture"]
    }))?;
    Ok(Box::leak(Box::new(script)))
}

fn turn(seed: u8, command: u64) -> Result<Turn, String> {
    let (_, actor, session) = runtime_with_player(seed);
    let id = CommandId::new(command).map_err(|error| format!("{error:?}"))?;
    let at = Position {
        x: 1000,
        y: 1000,
        floor: -7,
    };
    Ok(Turn::of_player(actor, CommandRef::new(session, id), at))
}

#[test]
fn a_lock_is_taken_before_the_commit_and_opens_when_the_row_fails() -> TestResult {
    let (script, first, second) = (script()?, turn(0x75, 1)?, turn(0x76, 1)?);
    let shared = lock_key("test", LockScope::Shared, &first);
    assert_eq!(shared, lock_key("test", LockScope::Shared, &second));
    let mut scripts = Scripts::default();
    scripts.pass(ROW, &first, std::iter::once(script), 10);
    assert!(scripts.is_locked(&shared, 1_000_009));
    assert!(!scripts.is_locked(&shared, 1_000_010));
    assert!(scripts.knows(ROW, &first));
    assert!(!scripts.knows(ROW, &second));
    // The step out and the step in of one movement have one command and two rows.
    assert!(!scripts.knows("oteryn:quest-callback/test/other", &first));
    scripts.fail(ROW, &second);
    assert!(scripts.is_locked(&shared, 20));
    scripts.fail(ROW, &first);
    assert!(!scripts.is_locked(&shared, 20));

    scripts.pass(ROW, &first, std::iter::once(script), 30);
    scripts.lock(shared.clone(), 5_000, 40);
    scripts.fail(ROW, &first);
    assert!(scripts.is_locked(&shared, 50), "a renewed lock stays");
    Ok(())
}

/// Every session keeps its last turn, and many of them make room for new ones. A turn whose row may
/// still commit is not among those that go: its script would never run.
#[test]
fn a_full_registry_keeps_the_turns_that_did_not_run() -> TestResult {
    let (script, waiting) = (script()?, turn(0x75, 1)?);
    let mut scripts = Scripts::default();
    scripts.pass(ROW, &waiting, std::iter::once(script), 10);
    for number in 0..5_000_u32 {
        let mut bytes = *waiting.session.ok_or("session")?.as_bytes();
        bytes[12..].copy_from_slice(&(number + 1_000_000).to_be_bytes());
        let session = GameSessionId::decode(&bytes).map_err(|error| format!("{error:?}"))?;
        let id = CommandId::new(1).map_err(|error| format!("{error:?}"))?;
        let at = Position {
            x: 1000,
            y: 1000,
            floor: -7,
        };
        let other = Turn::of_player(waiting.actor, CommandRef::new(session, id), at);
        scripts.pass(ROW, &other, std::iter::once(script), 10);
        assert!(scripts.first_run(ROW, &other));
    }
    assert!(scripts.passed.len() <= 4_096, "the others made room");
    assert!(scripts.knows(ROW, &waiting));
    assert!(scripts.first_run(ROW, &waiting));
    Ok(())
}

#[test]
fn a_talk_that_ends_before_its_commit_opens_the_locks_it_took() -> TestResult {
    const TALK: &str = "oteryn:quest-reward/test/seance";
    let (script, first) = (script()?, turn(0x75, 1)?);
    let shared = lock_key("test", LockScope::Shared, &first);
    let registry = std::sync::Mutex::new(Scripts::default());
    let locked = |at| -> Result<bool, String> {
        let registry = registry.lock().map_err(|error| error.to_string())?;
        Ok(registry.is_locked(&shared, at))
    };
    registry.lock().map_err(|error| error.to_string())?.pass(
        TALK,
        &first,
        std::iter::once(script),
        10,
    );
    let mut scripts = RewardScripts {
        registry: &registry,
        pending: Some((TALK.to_owned(), first.clone())),
    };
    assert!(locked(20)?);
    // The commit takes them out, and the lock runs its time.
    let pending = scripts.pending.take();
    drop(scripts);
    assert!(locked(20)?);
    drop(RewardScripts {
        registry: &registry,
        pending,
    });
    assert!(!locked(20)?);
    Ok(())
}

#[test]
fn a_lock_with_uses_opens_with_the_last_one() -> TestResult {
    let first = turn(0x76, 1)?;
    let water = lock_key("water", LockScope::Player, &first);
    let mut scripts = Scripts::default();
    assert!(!scripts.use_lock(&water, 3, 0), "nobody took the lock");
    scripts.lock(water.clone(), 1_000, 0);
    assert_eq!(
        [1, 2, 3].map(|at| scripts.use_lock(&water, 3, at)),
        [true, true, false]
    );
    assert!(!scripts.is_locked(&water, 4), "it can be taken again");
    // A renewed lock does not remember the uses of the one before.
    scripts.lock(water.clone(), 1_000, 10);
    assert!(scripts.use_lock(&water, 3, 11));
    assert!(scripts.use_lock(&water, 3, 12));
    scripts.lock(water.clone(), 2_000, 13);
    assert!(scripts.use_lock(&water, 3, 14));
    assert!(!scripts.use_lock(&water, 3, 5_000_000), "its time is over");
    Ok(())
}

#[test]
fn a_repeated_command_runs_its_steps_once() -> TestResult {
    let (script, first) = (script()?, turn(0x75, 1)?);
    let mut scripts = Scripts::default();
    scripts.pass(ROW, &first, std::iter::once(script), 10);
    assert!(scripts.first_run(ROW, &first));
    assert!(!scripts.first_run(ROW, &first));
    Ok(())
}

#[test]
fn locks_of_tiles_and_players_do_not_meet() -> TestResult {
    let (first, second) = (turn(0x75, 1)?, turn(0x76, 1)?);
    let mut away = first.clone();
    away.at.x += 1;
    let mut scripts = Scripts::default();
    scripts.lock(lock_key("a", LockScope::Tile, &first), 1, 0);
    scripts.lock(lock_key("b", LockScope::Player, &first), 1, 0);
    assert!(scripts.is_locked(&lock_key("a", LockScope::Tile, &second), 1));
    assert!(!scripts.is_locked(&lock_key("a", LockScope::Tile, &away), 1));
    assert!(scripts.is_locked(&lock_key("b", LockScope::Player, &away), 1));
    assert!(!scripts.is_locked(&lock_key("b", LockScope::Player, &second), 1));
    scripts.lock(lock_key("a", LockScope::Tile, &first), 0, 1);
    assert!(!scripts.is_locked(&lock_key("a", LockScope::Tile, &first), 1));
    Ok(())
}

#[test]
fn a_waiting_step_and_a_credit_give_the_next_wake() -> TestResult {
    let (script, first) = (script()?, turn(0x75, 1)?);
    let mut scripts = Scripts::default();
    assert_eq!(scripts.next_due_us(), None);
    scripts.running.push(Running {
        script,
        turn: first.clone(),
        step: 1,
        start_us: 0,
        due_us: 500,
    });
    assert_eq!(scripts.next_due_us(), Some(500));
    assert!(!scripts.has_due(499));
    assert!(scripts.take_due(499).is_empty());
    assert_eq!(scripts.take_due(500).len(), 1);
    assert!(scripts.running.is_empty());
    let owed = Owed {
        debt: Debt::Credit {
            callback: ROW.to_owned(),
            wearing: &[],
        },
        actor: first.actor,
        session: first.session.ok_or("session")?,
        command: first.command().ok_or("command")?,
        due_us: 700,
    };
    scripts.debts.owe(owed);
    assert_eq!(scripts.next_due_us(), Some(700));
    Ok(())
}

#[test]
fn a_stored_time_and_a_part_of_life() {
    assert!(elapsed(0, 60, 5));
    assert!(elapsed(-1, 60, 5));
    assert!(!elapsed(1_000, 60, 1_059));
    assert!(elapsed(1_000, 60, 1_060));
    assert_eq!(part_of(1_000, 25), 250);
    assert_eq!(part_of(u32::MAX, 100), u32::MAX);
    assert_eq!(part_of(3, 1), 1);
}

#[test]
fn the_first_failing_condition_gives_the_refusal() -> TestResult {
    let world = door_world()?;
    let mut world_id = [1; 16];
    (world_id[6], world_id[8]) = (0x70, 0x80);
    let room = crate::content::qualify_native_entry_room(WorldId::decode(&world_id)?)?;
    let cells = world.movement_cells(room.movement_cells())?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle cells".into());
    };
    let (mut runtime, actor, session) = runtime_with_player(0x75);
    runtime
        .initialize_first_entry_position(actor)
        .map_err(|error| format!("{error:?}"))?;
    let mut states = ChannelSpellStates::default();
    states.initialize(
        &runtime,
        actor,
        session,
        FACTS,
        (0, 0),
        SemanticTimeMicros::from_micros(0),
    );
    let turn = Turn {
        actor,
        session: Some(session),
        ..turn(0x75, 1)?
    };
    let scripts = Scripts::default();
    let track = |key: &str| match key {
        "oteryn:mission" => Some(7),
        "oteryn:at" => Some(1_000),
        _ => None,
    };
    let waits = BossWaits::from([("oteryn:boss.fixture", 0), ("oteryn:boss.waiting", 90)]);
    let look = Look {
        map: index.map(),
        runtime: &runtime,
        states: &states,
        scripts: &scripts,
        track: &track,
        clock_s: Some(1_030),
        now_us: 1,
        waits: &waits,
        worn: &|| Some(Arc::from(["oteryn:item.tibia.i7".to_owned()])),
        room: None,
    };
    let conditions: Vec<Condition> = serde_json::from_value(json!([
        {"check": {"track": {"track": "oteryn:mission", "minimum": 7}}, "message": "early"},
        {"check": {"track": {"track": "oteryn:mission", "minimum": 8}}, "not": true, "message": "late"},
        {"check": {"level": {"maximum": 0}}, "not": true, "message": "level"},
        {"check": {"unlocked": {"lock": "test"}}, "message": "locked"},
        {"check": {"timer": {"track": "oteryn:at", "after_s": 60}}, "message": "wait"},
        {"check": {"track": {"track": "oteryn:unknown", "minimum": 1}}, "not": true, "message": "unread"},
        {"check": {"boss_ready": {"boss": "oteryn:boss.fixture"}}, "message": "first boss"},
        {"check": {"outfit": {"looks": [5]}}, "not": true, "message": "look"},
        {"check": {"boss_ready": {"boss": "oteryn:boss.waiting"}}, "message": "second boss"},
        {"check": {"boss_ready": {"boss": "oteryn:boss.unread"}}, "not": true, "message": "third"}
    ]))?;
    let message = |conditions: &[Condition]| {
        failing(&look, &turn, conditions).and_then(|condition| condition.message.clone())
    };
    assert_eq!(message(&conditions[..4]), None);
    assert_eq!(message(&conditions).as_deref(), Some("wait"));
    // A value that cannot be read never lets the player pass.
    assert_eq!(message(&conditions[5..]).as_deref(), Some("unread"));
    assert_eq!(message(&conditions[6..]).as_deref(), Some("second boss"));
    assert_eq!(message(&conditions[9..]).as_deref(), Some("third"));

    let one = |row: serde_json::Value| -> Result<Check, serde_json::Error> {
        serde_json::from_value(row)
    };
    let wears = |item: &str| one(json!({"wears": {"items": [item]}}));
    assert_eq!(
        check(&look, &turn, &wears("oteryn:item.tibia.i7")?),
        Some(true)
    );
    assert_eq!(
        check(&look, &turn, &wears("oteryn:item.tibia.i8")?),
        Some(false)
    );
    // Bags that were not read, and a place without a room, answer nothing.
    let carries = one(json!({"carries": {"items": ["oteryn:item.tibia.i7"]}}))?;
    assert_eq!(check(&look, &turn, &carries), None);
    let zone = one(json!({"protection_zone": {}}))?;
    assert_eq!(check(&look, &turn, &zone), None);
    let known = Turn {
        carried: Some(Arc::new(BTreeSet::from(
            ["oteryn:item.tibia.i7".to_owned()],
        ))),
        ..turn.clone()
    };
    assert_eq!(check(&look, &known, &carries), Some(true));
    // A Premium time that was not read answers nothing.
    let premium = one(json!({"premium": {}}))?;
    assert_eq!(check(&look, &turn, &premium), None);
    for paid in [true, false] {
        let read = Turn {
            premium: Some(paid),
            ..turn.clone()
        };
        assert_eq!(check(&look, &read, &premium), Some(paid));
    }
    let druid = one(json!({"vocation": {"any_of": ["druid"]}}))?;
    assert_eq!(check(&look, &turn, &druid), Some(true));
    let others = one(json!({"vocation": {"any_of": ["elder_druid", "paladin"]}}))?;
    assert_eq!(check(&look, &turn, &others), Some(false));
    let locked = one(json!({"zone_locked": {}}))?;
    assert_eq!(check(&look, &turn, &locked), Some(false));
    let mut fighter = ChannelSpellStates::default();
    fighter.pvp_locks.push((actor, session, Default::default()));
    for (_, _, lock) in &mut fighter.pvp_locks {
        lock.on_aggression(SemanticTimeMicros::from_micros(0));
    }
    let bloody = Look {
        states: &fighter,
        ..look
    };
    assert_eq!(check(&bloody, &turn, &locked), Some(true));
    // The creature is asked for, not the player: without one the check fails.
    let place =
        json!({"from": {"x": 1, "y": 1, "floor": -15}, "to": {"x": 200, "y": 200, "floor": 7}});
    let target = one(json!({ "target_inside": place }))?;
    assert_eq!(check(&look, &turn, &target), Some(false));
    let creature = Turn {
        target: Some(actor),
        ..turn.clone()
    };
    let here = place_of(&runtime, actor).ok_or("place")?;
    let around = one(json!({"target_inside": {
        "from": {"x": here.x, "y": here.y, "floor": here.floor},
        "to": {"x": here.x, "y": here.y, "floor": here.floor}
    }}))?;
    assert_eq!(check(&look, &creature, &around), Some(true));

    let any = |checks: serde_json::Value| -> Result<Option<bool>, serde_json::Error> {
        let one: Check = serde_json::from_value(json!({ "any": checks }))?;
        Ok(check(&look, &turn, &one))
    };
    let mission = |from: i64| json!({"kind": "track", "track": "oteryn:mission", "minimum": from});
    let unknown = json!({"track": {"track": "oteryn:unknown", "minimum": 1}});
    assert_eq!(any(json!([mission(9), mission(7)]))?, Some(true));
    assert_eq!(any(json!([mission(9), mission(8)]))?, Some(false));
    assert_eq!(any(json!([unknown, mission(7)]))?, Some(true));
    // It stays unknown, so that `not` does not let the player pass either.
    assert_eq!(any(json!([mission(9), unknown]))?, None);
    Ok(())
}

#[test]
fn a_repeated_script_waits_its_whole_time() {
    let mut scripts = Scripts::default();
    assert!(scripts.take_repeats(&[1_000, 3_000], 0).is_empty());
    assert_eq!(scripts.next_due_us(), Some(1_000_000));
    assert!(scripts.take_repeats(&[1_000, 3_000], 999_999).is_empty());
    assert_eq!(scripts.take_repeats(&[1_000, 3_000], 1_000_000), [0]);
    // A late cycle runs each script once, not once for each time that it missed.
    assert_eq!(scripts.take_repeats(&[1_000, 3_000], 9_000_000), [0, 1]);
    assert_eq!(scripts.next_due_us(), Some(10_000_000));
}

#[test]
fn a_credit_without_a_player_is_bound_to_each_player() -> TestResult {
    let (first, second) = (turn(0x75, 1)?, turn(0x76, 1)?);
    let own = second.session.ok_or("session")?;
    assert_eq!(
        first.command_for(own).game_session_id(),
        first.session.ok_or("session")?
    );
    let creature = Turn {
        session: None,
        ..first
    };
    assert_eq!(creature.command(), None);
    assert_eq!(creature.command_for(own).game_session_id(), own);
    assert_eq!(creature.command_for(own).command_id(), first.id);
    let mut scripts = Scripts::default();
    scripts.pass(ROW, &creature, std::iter::once(script()?), 10);
    assert!(scripts.passed.is_empty() && scripts.locks.is_empty());
    assert!(scripts.first_run(ROW, &creature));
    Ok(())
}

#[test]
fn an_object_of_the_map_file_goes_away_and_the_ground_stays() -> TestResult {
    let world = door_world()?;
    let mut world_id = [1; 16];
    (world_id[6], world_id[8]) = (0x70, 0x80);
    let room = crate::content::qualify_native_entry_room(WorldId::decode(&world_id)?)?;
    let cells = world.movement_cells(room.movement_cells())?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle cells".into());
    };
    let at = Position {
        x: DOOR_AT.x,
        y: DOOR_AT.y,
        floor: DOOR_AT.floor,
    };
    let looks = || {
        tile_entries(index.map(), local(at)).map(|tile| {
            let entries = tile.entries.into_iter();
            entries
                .map(|(key, entry)| (key, entry.appearance_id))
                .collect::<Vec<_>>()
        })
    };
    let before = looks().ok_or("tile")?;
    let (_, ground) = *before.first().ok_or("ground")?;
    let (_, door) = *before
        .iter()
        .find(|(key, _)| *key == door_key())
        .ok_or("door")?;
    remove(index.map(), at, door);
    let after = looks().ok_or("tile")?;
    assert!(!after.iter().any(|(key, _)| *key == door_key()));
    assert_eq!(after.len() + 1, before.len());
    remove(index.map(), at, ground);
    assert_eq!(looks().ok_or("tile")?, after);
    Ok(())
}

#[test]
fn unsafe_release_bait_spawns_on_entry_and_rests_only_that_tile() -> TestResult {
    let rows: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/mechanic-tables/r4_dream_courts_scripts.json"
    ))?;
    let key = "oteryn:quest-script/dream-courts/spider-ambush";
    let row = rows["rows"]
        .as_array()
        .ok_or("rows")?
        .iter()
        .find(|r| r["key"] == key)
        .ok_or("ambush")?;
    let at: Position = serde_json::from_value(row["on"]["step"]["positions"][0].clone())?;
    let (step, script) = quest_scripts::at_step(at)
        .into_iter()
        .find(|(_, s)| s.key == key)
        .ok_or("missing step")?;
    let creature = step.spawn.as_deref().ok_or("step spawn")?;
    assert_eq!(creature, "oteryn:creature.lucifuga_aranea");
    assert_eq!(step.positions.len(), 21);
    for &tile in &step.positions {
        assert_eq!(
            quest_scripts::at_step(tile)
                .iter()
                .filter(|(_, s)| s.key == key)
                .count(),
            1
        );
    }
    let world = door_world()?;
    let mut id = [1; 16];
    (id[6], id[8]) = (0x70, 0x80);
    let room = crate::content::qualify_native_entry_room(WorldId::decode(&id)?)?;
    let cells = world.movement_cells(room.movement_cells())?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle cells".into());
    };
    let (mut runtime, actor, session) = runtime_with_player(0x75);
    runtime.initialize_pinned_test_position(actor, local(at))?;
    let first = Turn {
        actor,
        session: Some(session),
        at,
        ..turn(0x75, 1)?
    };
    let other = Turn {
        at,
        ..turn(0x76, 1)?
    };
    let states = ChannelSpellStates::default();
    let mut scripts = Scripts::default();
    let holds = |runtime: &ChannelRuntimeV1,
                 scripts: &Scripts,
                 turn: &Turn,
                 conditions: &[Condition],
                 expiry: i64,
                 now_us: u64| {
        let look = Look {
            map: index.map(),
            runtime,
            states: &states,
            scripts,
            track: &|key| key.ends_with("/unsafe_release/has_bait").then_some(expiry),
            clock_s: Some(1000),
            now_us,
            waits: &BossWaits::new(),
            worn: &|| None,
            room: None,
        };
        failing(&look, turn, conditions).is_none()
    };
    for expiry in [-1, 1, 1000] {
        assert!(!holds(
            &runtime,
            &scripts,
            &first,
            &script.require,
            expiry,
            0
        ));
    }
    assert!(holds(&runtime, &scripts, &first, &script.require, 1001, 0));
    assert!(spawn_on_entry(&mut runtime, &first, creature).is_none());
    assert!(holds(&runtime, &scripts, &other, &script.require, 1001, 0));
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content");
    let policies = crate::content::native_gameplay::callback_source_native_test_policies(
        &std::fs::read(root.join("creatures/definitions/spell-native-profiles.json"))?,
        &std::fs::read(root.join("presentations/definitions/spell-native-profiles.json"))?,
        runtime.content_pin().server_artifact_digest(),
    )
    .map_err(|e| format!("{e:?}"))?;
    runtime.install_companion_policies(policies)?;
    let spider = spawn_on_entry(&mut runtime, &first, creature).ok_or("no spider")?;
    assert_eq!(
        runtime
            .creature_spell_target_atom(spider)
            .map_err(|e| format!("{e:?}"))?,
        creature
    );
    assert_eq!(place_of(&runtime, spider), Some(at));
    for part in &script.then {
        if holds(&runtime, &scripts, &first, &part.only_if, 1001, 0) {
            for action in &part.actions {
                let Action::Lock {
                    lock,
                    scope,
                    for_ms,
                } = action
                else {
                    return Err("unexpected extra action".into());
                };
                scripts.lock(lock_key(lock, *scope, &first), *for_ms, 0);
            }
        }
    }
    let rest = u64::from(roll(&runtime, &first, (0, 10)).ok_or("rest roll")?) * 60_000_000;
    assert!(!holds(
        &runtime,
        &scripts,
        &other,
        &script.require,
        1001,
        rest - 1
    ));
    assert!(holds(
        &runtime,
        &scripts,
        &other,
        &script.require,
        1001,
        rest
    ));
    let away = Turn {
        at: step.positions[1],
        ..other
    };
    assert!(holds(&runtime, &scripts, &away, &script.require, 1001, 0));
    Ok(())
}
