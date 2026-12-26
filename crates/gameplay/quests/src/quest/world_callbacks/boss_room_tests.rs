use super::super::effects::{Encounter, EncounterPhase};
use super::super::{Callback, Position};
use super::interned;
use serde_json::{Value, json};

fn at(x: u16, y: u16) -> Value {
    json!({"x": x, "y": y, "floor": -14})
}

fn fight(boss: &str) -> Value {
    let creature = format!("oteryn:creature.{boss}");
    json!({"boss_key": format!("oteryn:boss.{boss}"), "boss": creature,
        "win": [{"creature": creature}],
        "rules": [{"when": {"below": {"creature": creature, "percent": 50}},
            "actions": [{"spawn": {"creature": "oteryn:creature.demon",
                "at": {"area": {"min": at(33398, 32410), "max": at(33402, 32414)}},
                "count": 4}}]}]})
}

/// Crystal actions_the_shatterer_lever.lua: pads, room, exit, 48 hours, 20 minutes.
fn shatterer() -> Value {
    let pads: Vec<_> = (33403..=33407)
        .map(|x| json!({"from": {"x": x, "y": 32465, "floor": -13}, "to": at(33398, 32414)}))
        .collect();
    json!({"minimum_level": 0, "players": pads,
        "monsters": [{"creature": "oteryn:creature.the_shatterer", "position": at(33406, 32418)}],
        "room_min": at(33377, 32390), "room_max": at(33446, 32447),
        "phase": {"boss_room": {"exit": {"x": 33319, "y": 32318, "floor": -13},
            "limit_ms": 1_200_000, "after_kill_ms": 120_000, "cooldown_s": 172_800,
            "fight": fight("the_shatterer")}}})
}

fn accepted(row: Value) -> bool {
    let Ok(encounter) = serde_json::from_value::<Encounter>(row) else {
        return false;
    };
    let Some(EncounterPhase::BossRoom(room)) = &encounter.phase else {
        return false;
    };
    room.valid(&encounter, &|at| encounter.contains(at))
}

#[test]
fn a_boss_room_refuses_each_wrong_value() {
    assert!(accepted(shatterer()));
    let room = "/phase/boss_room";
    let rule = "/phase/boss_room/fight/rules/0";
    for (field, bad) in [
        (format!("{room}/exit"), at(33400, 32400)),
        (format!("{room}/limit_ms"), json!(0)),
        (format!("{room}/after_kill_ms"), json!(1_200_001)),
        (format!("{room}/cooldown_s"), json!(2_592_001)),
        (format!("{room}/fight/boss_key"), json!("the_shatterer")),
        (
            format!("{room}/fight/boss"),
            json!("oteryn:creature.shaterer"),
        ),
        (format!("{room}/fight/win"), json!([])),
        (format!("{rule}/when/below/percent"), json!(100)),
        (
            format!("{rule}/when/below/creature"),
            json!("oteryn:creature.the_shaterer"),
        ),
        (
            format!("{rule}/actions/0/spawn/at/area/max"),
            at(33500, 32414),
        ),
        (format!("{rule}/actions/0/spawn/count"), json!(0)),
        (format!("{rule}/actions"), json!([{"unknown": {}}])),
    ] {
        let mut row = shatterer();
        let Some(value) = row.pointer_mut(&field) else {
            unreachable!("{field} is in the example");
        };
        *value = bad;
        assert!(!accepted(row), "{field} is refused");
    }
    // A fight that charges the kill needs a price.
    let mut free = shatterer();
    free["phase"]["boss_room"]["cooldown_s"] = json!(0);
    assert!(accepted(free.clone()), "Shargon has no cooldown");
    free["phase"]["boss_room"]["charge"] = json!("kill");
    assert!(!accepted(free));
}

fn dream_scar() -> Value {
    let day = |boss: &str, days: Value| {
        json!({"days": days, "fight": fight(boss), "monsters": [
            {"creature": format!("oteryn:creature.{boss}"), "position": at(33406, 32418)}]})
    };
    let mut row = shatterer();
    row["monsters"] = json!([]);
    // actions_dreamscar_levers.lua: Monday to Sunday.
    row["phase"]["boss_room"]["rotation"] = json!([
        day("alptramun", json!([0])),
        day("izcandar_the_banished", json!([1, 4])),
        day("malofur_mangrinder", json!([2])),
        day("maxxenius", json!([3, 6])),
        day("plagueroot", json!([5])),
    ]);
    if let Some(room) = row["phase"]["boss_room"].as_object_mut() {
        room.remove("fight");
    }
    row
}

#[test]
fn a_rotation_names_each_weekday_once_and_resolves_to_its_boss() -> Result<(), serde_json::Error> {
    assert!(accepted(dream_scar()));
    let mut twice = dream_scar();
    twice["phase"]["boss_room"]["rotation"][0]["days"] = json!([0, 1]);
    assert!(!accepted(twice), "Tuesday has two bosses");
    let mut both = dream_scar();
    both["phase"]["boss_room"]["fight"] = fight("maxxenius");
    assert!(!accepted(both), "a fight beside a rotation");

    let lever: Callback = serde_json::from_value(json!({
        "key": "oteryn:quest-callback/dream-scar", "quest": "oteryn:quest/dream-courts",
        "trigger": "use", "selector": {"position": {"x": 32208, "y": 32020, "floor": -13},
        "appearance": 8911, "unique": null, "action": null}, "lever": [8911, 8912],
        "reversible": true, "passages": [], "teleport": null, "storage": [], "offerings": [],
        "return_on_failure": false,
        "minimum_level": null, "sources": [], "effects": {"encounter": dream_scar()}}))?;
    let bosses: Vec<_> = (0..7)
        .filter_map(|day| {
            let today = lever.for_weekday(day)?;
            let encounter = today.effects.encounter.as_ref()?;
            let Some(EncounterPhase::BossRoom(room)) = &encounter.phase else {
                return None;
            };
            assert_eq!(encounter.monsters.len(), 1);
            room.current().map(|fight| fight.boss.clone())
        })
        .collect();
    assert_eq!(
        bosses,
        [
            "alptramun",
            "izcandar_the_banished",
            "malofur_mangrinder",
            "maxxenius",
            "izcandar_the_banished",
            "plagueroot",
            "maxxenius"
        ]
        .map(|boss| format!("oteryn:creature.{boss}"))
    );
    assert!(lever.for_weekday(7).is_none());
    Ok(())
}

#[test]
fn an_annex_belongs_to_the_room() -> Result<(), serde_json::Error> {
    let mut row = shatterer();
    let upper = Position {
        x: 33380,
        y: 32395,
        floor: -13,
    };
    let encounter: Encounter = serde_json::from_value(row.clone())?;
    assert!(!encounter.contains(upper));
    row["phase"]["boss_room"]["annexes"] =
        json!([[{"x": 33377, "y": 32390, "floor": -13}, {"x": 33390, "y": 32400, "floor": -13}]]);
    let encounter: Encounter = serde_json::from_value(row)?;
    assert!(encounter.contains(upper));
    Ok(())
}

#[test]
fn a_text_is_kept_once() {
    let first = interned("The minion gains greater power!");
    assert!(std::ptr::eq(
        first,
        interned(&String::from("The minion gains greater power!"))
    ));
}

#[test]
fn every_rule_part_refuses_its_wrong_value() {
    let boss = "oteryn:creature.the_shatterer";
    let with = |rule: Value| {
        let mut row = shatterer();
        row["phase"]["boss_room"]["fight"]["rules"] = json!([rule]);
        accepted(row)
    };
    let tell = json!([{"tell": {"text": "x"}}]);
    let when = |when: Value| with(json!({"when": when, "actions": tell}));
    let only = |condition: Value| {
        with(json!({"when": {"hurt": {"creature": boss}}, "only_if": [condition], "actions": tell}))
    };
    let act = |action: Value| with(json!({"when": "start", "actions": [action]}));
    let (low, high) = (at(33398, 32410), at(33402, 32414));
    for (right, wrong) in [
        (
            when(json!({"full": {"creature": boss}})),
            when(json!({"full": {"creature": "oteryn:creature.nobody"}})),
        ),
        (
            when(json!({"step": {"creature": boss, "item": 28951}})),
            when(json!({"step": {"creature": boss, "item": 0}})),
        ),
        (
            when(json!({"appears": {"creatures": [boss]}})),
            when(json!({"appears": {"creatures": []}})),
        ),
        (
            only(json!({"health": {"creature": boss, "min": 1, "max": 2}})),
            only(json!({"health": {"creature": boss, "min": 3, "max": 2}})),
        ),
        (
            when(json!({"used_on": {"creature": boss, "tools": [
                {"item": "oteryn:item.tibia.i31203", "vocation": "knight"}],
                "wrong_vocation": "x"}})),
            when(json!({"used_on": {"creature": boss, "tools": [
                {"item": "oteryn:item.tibia.i31203", "vocation": "knight"}]}})),
        ),
        (
            when(json!({"used_on": {"creature": boss, "tools": [
                {"item": "oteryn:item.tibia.i31203"}],
                "refusals": [{"when": {"alive": {"creature": boss}}, "text": "x"}]}})),
            when(json!({"used_on": {"creature": boss, "tools": []}})),
        ),
        (
            only(
                json!({"group": {"creatures": [boss], "min": 0, "max": 2, "within": [low, high]}}),
            ),
            only(json!({"group": {"creatures": [boss, boss], "min": 0, "max": 2}})),
        ),
        (
            only(json!({"visitor": {"min": low, "max": high}})),
            only(json!({"counter": {"counter": "never counted", "min": 0, "max": 2}})),
        ),
        (
            act(json!({"count": {"counter": "shield", "by": -1}})),
            act(json!({"count": {"counter": "shield", "by": 0}})),
        ),
        (
            act(
                json!({"spawn_for_players": {"by_vocation": {"knight": boss},
                "at": {"creature": boss}, "counter": "shield"}}),
            ),
            act(
                json!({"spawn_for_players": {"by_vocation": {"elite knight": boss},
                "at": {"creature": boss}, "counter": "shield"}}),
            ),
        ),
        (
            act(
                json!({"mend": {"healer": boss, "targets": [boss], "tiles": 1,
                "amount": [1, 2]}}),
            ),
            act(json!({"mend": {"healer": boss, "targets": [], "tiles": 1, "amount": [1, 2]}})),
        ),
        (
            act(json!({"reflect": {"creature": boss, "percent": 100}})),
            act(json!({"reflect": {"creature": boss, "percent": 101}})),
        ),
        (
            act(json!({"mark": {"mark": "fed", "for_ms": 0}})),
            when(json!({"faded": {"mark": "never set"}})),
        ),
        (
            only(json!({"on": {"creature": boss, "item": 9192}})),
            only(json!({"on": {"creature": boss, "item": 0}})),
        ),
        (
            only(json!({"place": {"min": low, "max": high}})),
            only(json!({"place": {"min": high, "max": low}})),
        ),
        (
            act(json!({"mark": {"mark": "fed", "for_ms": 1000}})),
            act(json!({"mark": {"mark": "fed", "for_ms": 999}})),
        ),
        (
            act(json!({"lower": {"creature": boss, "amount": [1, 1]}})),
            only(json!({"marked": {"mark": "never set", "on": true}})),
        ),
        (
            act(
                json!({"effect": {"at": {"items": {"min": low, "max": high, "item": 9192}}, "effect": 12}}),
            ),
            act(json!({"effect": {"at": "here", "effect": 12}})),
        ),
        (
            act(json!({"carry": {"moves": [{"min": low, "max": high, "to": low}]}})),
            act(json!({"carry": {"moves": [{"min": low, "max": high, "to": low, "item": 0}]}})),
        ),
        (
            when(json!({"used_at": {"positions": [low], "object": 27510,
                "item": "oteryn:item.tibia.i27509", "keep": "always"}})),
            when(json!({"used_at": {"positions": [low], "object": 27510, "item": "27509"}})),
        ),
        (
            when(json!({"used_at": {"positions": [low], "object": 27510,
                "item": "oteryn:item.tibia.i27509", "keep": {"while": {"alive": {"creature": boss}}},
                "refusals": [{"when": {"alive": {"creature": boss}}, "text": "x"}]}})),
            when(json!({"used_at": {"positions": [low], "object": 27510,
                "item": "oteryn:item.tibia.i27509",
                "keep": {"while": {"counter": {"counter": "never counted", "min": 0, "max": 1}}}}})),
        ),
        (
            only(json!({"beside": {"creature": boss, "tiles": 2}})),
            only(json!({"beside": {"creature": boss, "tiles": 16}})),
        ),
        (
            act(json!({"effect": {"at": {"whole": {"min": low, "max": high}}, "effect": 12}})),
            act(json!({"effect": {"at": {"whole": {"min": high, "max": low}}, "effect": 12}})),
        ),
        (
            act(json!({"roll": {"counter": "row", "sides": 5}})),
            act(json!({"roll": {"counter": "row", "sides": 1}})),
        ),
        (
            act(json!({"limit": {"ms": 1_800_000}})),
            act(json!({"limit": {"ms": 999}})),
        ),
        (
            act(json!({"cry": {"at": {"creature": boss}, "text": "BOOOOM!", "yell": true}})),
            act(json!({"cry": {"at": {"creature": boss}, "text": ""}})),
        ),
        (
            act(json!({"dismiss": {"text": "x"}})),
            act(json!({"dismiss": {"text": ""}})),
        ),
        (
            act(json!({"drop": {"at": {"spots": [low]}, "item": 20121, "for_ms": 10_000}})),
            act(json!({"drop": {"at": {"spots": [low]}, "item": 20121, "for_ms": 0}})),
        ),
        (
            act(
                json!({"turn": {"at": {"spots": [low]}, "from": 388, "to": 0,
                "for_ms": [1_000, 8_000]}}),
            ),
            act(
                json!({"turn": {"at": {"spots": [low]}, "from": 388, "to": 1949,
                "for_ms": [8_000, 1_000]}}),
            ),
        ),
        (
            act(json!({"tell": {"text": "x", "within": [low, high]}})),
            act(json!({"tell": {"text": "x", "within": [high, low]}})),
        ),
        (
            act(json!({"remove": {"creature": boss, "pick": 1}})),
            act(json!({"remove": {"creature": boss, "here": true}})),
        ),
        (
            act(json!({"swap": {"at": [low], "from": 0, "to": 16169}})),
            act(json!({"swap": {"at": [low], "from": 0, "to": 0}})),
        ),
        (
            act(json!({"relocate": {"creature": boss, "to": low}})),
            act(json!({"match": {"creature": boss, "other": boss}})),
        ),
    ] {
        assert!(right);
        assert!(!wrong);
    }
}

#[test]
fn the_fights_of_each_group_load() -> Result<(), Box<dyn std::error::Error>> {
    #[derive(serde::Deserialize)]
    struct File {
        callbacks: Vec<Callback>,
    }
    // A plain room with levers inside, the weekday room, a staged fight, a linked fight in
    // four rooms, two brothers, a boss whose death charges the cooldown, two fights that
    // items on a creature drive, the six warzones, Ferumbras, the crystals of the emperor,
    // the plants of the Keeper, a fight that wounds begin and an open room without a door.
    let mut file: File = serde_json::from_str(include_str!("boss_room_fights.json"))?;
    let ugly = super::ugly_monster_callback()?;
    let drops = super::ugly_monster_drops("oteryn:creature.ugly_monster")?;
    assert_eq!(
        drops
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        11
    );
    assert_eq!(drops.len(), 11);
    assert!(super::ugly_monster_drops("oteryn:creature.azerus").is_err());
    let before_azerus = file
        .callbacks
        .iter()
        .position(|row| row.key.ends_with("-azerus"))
        .ok_or("missing Azerus")?;
    file.callbacks.insert(before_azerus, ugly);
    super::super::validate_callbacks(&file.callbacks)?;
    let rooms: Vec<_> = file
        .callbacks
        .iter()
        .filter_map(|row| match &row.effects.encounter.as_ref()?.phase {
            Some(EncounterPhase::BossRoom(room)) => Some((
                room.limit_ms / 1_000,
                room.cooldown_s,
                room.charge == super::BossCharge::Kill,
                room.annexes.len(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        rooms,
        [
            (1_200, 172_800, false, 0),
            (1_800, 72_000, false, 0),
            (3_600, 72_000, false, 0),
            (3_600, 604_800, false, 3),
            (1_200, 72_000, false, 0),
            (1_800, 158_400, true, 0),
            (1_200, 72_000, false, 0),
            (3_600, 72_000, false, 2),
            (1_800, 72_000, false, 1),
            (1_800, 72_000, false, 1),
            (3_600, 72_000, false, 1),
            (86_400, 36_000, false, 1),
            (86_400, 36_000, false, 1),
            (86_400, 36_000, false, 1),
            (1_200, 1_728_000, false, 0),
            (86_400, 0, false, 0),
            (86_400, 0, false, 0),
            (86_400, 0, false, 0),
            (86_400, 0, false, 0),
            (86_400, 0, false, 0),
            (60, 0, false, 1),
            (300, 0, false, 0),
        ]
    );
    // Each part of a warzone has to fit the others.
    let row = |name: &str| {
        file.callbacks
            .iter()
            .find(|row| row.key.ends_with(name))
            .map(serde_json::to_value)
            .ok_or_else(|| name.to_owned())
    };
    let low = at(33638, 32291);
    for (name, field, wrong) in [
        ("warzone-gnomevil", "doors", json!([])),
        ("warzone-gnomevil", "cooldown_s", json!(0)),
        ("warzone-gnomevil", "busy", json!("")),
        ("warzone-gnomevil", "farewell", json!("")),
        ("warzone-gnomevil", "limit_ms", json!(24 * 3_600_000 + 1)),
        ("warzone-gnomevil", "kill_cooldown_s", json!(60)),
        ("warzone-gnomevil", "annexes", json!([])),
        (
            "warzone-gnomevil",
            "exit",
            json!({"x": 33110, "y": 31950, "floor": -11}),
        ),
        (
            "warzone-gnomevil",
            "begins",
            json!({"death": {
            "creature": "oteryn:creature.gnomevil",
            "min": {"x": 33097, "y": 31976, "floor": -11},
            "max": {"x": 33097, "y": 31979, "floor": -11}}}),
        ),
        ("warzone-gnomevil", "begins", json!("tool")),
        ("emperor-fury", "cooldown_s", json!(60)),
        (
            "ugly-monster",
            "begins",
            json!({"harm": {"creatures": [], "odds": 5}}),
        ),
        (
            "ugly-monster",
            "begins",
            json!({"harm": {"creatures": ["oteryn:creature.gaffir"], "odds": 0}}),
        ),
        // Only a wound gives the start rules their tile.
        ("ugly-monster", "begins", json!("use")),
        (
            "warzone-abyssador",
            "begins",
            json!({"step": {"at": low, "item": 16173}}),
        ),
        ("count-vlarkorth", "begins", json!("tool")),
        ("count-vlarkorth", "kill_cooldown_s", json!(0)),
    ] {
        let mut row = row(name)??;
        row["effects"]["encounter"]["phase"]["boss_room"][field] = wrong;
        let row: Callback = serde_json::from_value(row)?;
        assert!(
            super::super::validate_callbacks(&[row]).is_err(),
            "{name} {field}"
        );
    }
    let mut paid = row("count-vlarkorth")??;
    paid["effects"]["encounter"]["phase"]["boss_room"]["kill_cooldown_s"] = json!(60);
    super::super::validate_callbacks(&[serde_json::from_value(paid)?])?;
    // A door stands before the boss room and leads into it.
    for (field, to) in [
        ("at", json!({"x": 33110, "y": 31950, "floor": -11})),
        ("to", json!({"x": 33099, "y": 31977, "floor": -11})),
        ("back", json!({"x": 33110, "y": 31950, "floor": -11})),
        ("item", json!(0)),
        ("waiting", json!("")),
        (
            "refusals",
            json!([{"when": {"marked": {"mark": "never set", "on": true}}, "text": "x"}]),
        ),
    ] {
        let mut row = row("warzone-gnomevil")??;
        row["effects"]["encounter"]["phase"]["boss_room"]["doors"][0][field] = to;
        let row: Callback = serde_json::from_value(row)?;
        assert!(
            super::super::validate_callbacks(&[row]).is_err(),
            "door {field}"
        );
    }
    // Nobody is brought into an open room, so an entry, a price or a guardian refuses it.
    let azerus = file.callbacks.last().ok_or("azerus")?;
    for (field, wrong) in [
        ("cooldown_s", json!(60)),
        ("minimum_players", json!(2)),
        ("open", json!(false)),
    ] {
        let mut row = serde_json::to_value(azerus)?;
        row["effects"]["encounter"]["phase"]["boss_room"][field] = wrong;
        let row: Callback = serde_json::from_value(row)?;
        assert!(super::super::validate_callbacks(&[row]).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn hits_casts_and_shared_lives_name_what_they_need() {
    let boss = "oteryn:creature.the_shatterer";
    let with = |when: Value, action: Value| {
        let mut row = shatterer();
        if let Some(rules) = row.pointer_mut("/phase/boss_room/fight/rules") {
            *rules = json!([{"when": when, "actions": [action]}]);
        }
        accepted(row)
    };
    let hit = |chance: u8| json!({"hit": {"creature": boss, "chance": chance}});
    let cast = |spell: &str| json!({"cast": {"creature": boss, "spell": spell}});
    let fire = "oteryn:ability.spell.mazoran_fire";
    let bring = json!({"bring": {"creature": boss}});
    let around = |tiles: u8| json!({"effect": {"at": {"around": {"tiles": tiles}}, "effect": 3}});
    assert!(with(hit(1), bring.clone()) && with(hit(100), around(1)));
    assert!(with(cast(fire), bring.clone()));
    assert!(with(
        json!("start"),
        json!({"share": {"creature": boss, "on": true}})
    ));
    for (when, action) in [
        (hit(0), bring.clone()),
        (hit(101), bring.clone()),
        (cast("oteryn:creature.mazoran"), bring.clone()),
        (cast(fire), around(0)),
        (cast(fire), around(9)),
        (
            json!({"hit": {"creature": "oteryn:creature.nobody", "chance": 5}}),
            bring.clone(),
        ),
        // A start has no tile that anything could be brought to.
        (json!("start"), bring),
        (json!("start"), around(1)),
        (
            cast(fire),
            json!({"share": {"creature": "oteryn:creature.nobody", "on": true}}),
        ),
        (
            cast(fire),
            json!({"bring": {"creature": boss, "within": [at(1, 1), at(2, 2)]}}),
        ),
    ] {
        assert!(!with(when.clone(), action.clone()), "{when} {action}");
    }
}
