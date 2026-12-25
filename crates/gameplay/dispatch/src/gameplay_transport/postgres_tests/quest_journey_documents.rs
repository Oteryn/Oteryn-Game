//! The journey documents are checked without PostgreSQL: every committed one is valid, and
//! one that would prove too little is refused by the rule that it breaks.
use super::TestResult;
use super::quest_journey_document_fixtures::{
    self as documents, Document, Facts, SLICES, check_set, parse, slice_of, validate,
};
use crate::content::ContentActivationController;
use serde_json::{Value, json};

const GEOMANCER_TRACK: &str = "oteryn:quest-progress/chosen-source/geomancer_quest/s1";
const SURVEY_TRACK: &str = "oteryn:quest-progress/windward-survey/stage";
const HYDRA_TRACK: &str = "oteryn:quest-progress/questpc7/hydra/programme";
const GUSTAVO: &str = "oteryn:npc.gustavo_the_guard";
const FOOTMAN: &str = "oteryn:creature.muglex_clan_footman";
const STAG_TRACK: &str =
    "oteryn:quest-progress/crystalserver/quest/u15_20/the_order_of_the_stag/questline";

#[test]
fn quest_journey_documents_are_valid() -> TestResult {
    documents::documents().map(drop)
}

fn geomancer() -> Value {
    json!({
        "schema": 1,
        "quest": "oteryn:quest.geomancer_quest",
        "coverage": "journey",
        "scope": "A valid journey for these tests.",
        "start": [32419, 32017, -7],
        "steps": [
            {"step": "west", "at": [32418, 32017, -7]},
            {"walk": [32456, 32008, -13], "reach": 1},
            claim([32456, 32008, -13]),
        ],
        "end": {"completes": false, "tracks": {}},
    })
}

fn survey() -> Value {
    json!({
        "schema": 1,
        "quest": "oteryn:quest.authored.windward_survey",
        "coverage": "slice",
        "scope": "A valid slice for these tests.",
        "start": [32428, 32490, -5],
        "npcs": {"oteryn:npc.onfroi_day": [32428, 32489, -5]},
        "steps": [
            {"seed": {STAG_TRACK: 13}},
            {"talk": "windward report", "npc": "oteryn:npc.onfroi_day", "expect": "ok", "reply": "Filed."},
        ],
        "end": {"completes": true, "tracks": {SURVEY_TRACK: 3}},
    })
}

/// The quest ends when the player uses the nest with the egg of that nest.
fn hydra() -> Value {
    json!({
        "schema": 1,
        "quest": "oteryn:quest.hydra_egg_quest",
        "coverage": "journey",
        "scope": "A valid journey that ends on a use.",
        "start": [33000, 32644, -3],
        "steps": [
            {"walk": [33003, 32665, -3], "reach": 0},
            {"take": [33004, 32664, -3], "gives": [{"item": "oteryn:item.tibia.i4839", "quantity": 1}]},
            {"use": [33004, 32664, -3], "ordinal": 1, "expect": "committed"},
        ],
        "end": {"completes": true, "tracks": {HYDRA_TRACK: 2}},
    })
}

/// One trade that is the whole quest, for an item that the player brings.
fn billy() -> Value {
    json!({
        "schema": 1,
        "quest": "oteryn:quest.small_health_potion",
        "coverage": "journey",
        "scope": "A valid trade for these tests.",
        "start": [32040, 32212, -7],
        "carries": [{"item": "oteryn:item.tibia.i3466", "quantity": 1}],
        "steps": [
            {"walk": [32050, 32206, -7], "reach": 1},
            {
                "talk": "yes",
                "npc": "oteryn:npc.billy",
                "after": [{"say": "pan", "reply": "Did you find a pan for me?"}],
                "expect": "ok",
                "reply": "Thanks.",
                "takes": [{"item": "oteryn:item.tibia.i3466", "quantity": 1}],
                "gives": [{"item": "oteryn:item.tibia.i7876", "quantity": 1}],
            },
        ],
        "end": {"completes": true, "tracks": {}},
    })
}

/// An assignment, kills that a counter of the quest needs, and the report.
fn newhaven() -> Value {
    let talk =
        |reply: &str| json!({"talk": "goblins", "npc": GUSTAVO, "expect": "ok", "reply": reply});
    let mut report = talk("Well done.");
    report["gives"] = json!([{"item": "oteryn:item.tibia.i52732", "quantity": 1}]);
    json!({
        "schema": 1,
        "quest": "oteryn:quest.newhaven_quest",
        "coverage": "journey",
        "scope": "A valid hunt for these tests.",
        "level": 2,
        "start": [32561, 32487, -7],
        "steps": [talk("Go."), {"kill": FOOTMAN, "count": 20}, report],
        "end": {"completes": false, "tracks": {}, "again": "Thank you."},
    })
}

/// The quest ends when the player steps on one cell.
fn island(last: Value) -> Value {
    json!({
        "schema": 1,
        "quest": "oteryn:quest.treasure_island_quest",
        "coverage": "slice",
        "scope": "A valid slice that ends on a step.",
        "start": [32350, 32856, -7],
        "steps": [last],
        "end": {"completes": true, "tracks": {}},
    })
}

/// A document of another quest that only claims at `cell`.
fn only_claim(quest: &str, coverage: &str, cell: [i32; 3]) -> Value {
    let mut document = geomancer();
    document["quest"] = json!(quest);
    document["coverage"] = json!(coverage);
    document["steps"] = json!([claim(cell)]);
    document
}

fn at_level(mut base: Value, level: u32) -> Value {
    base["level"] = json!(level);
    base
}

fn claim(cell: [i32; 3]) -> Value {
    json!({"claim": cell, "ordinal": 1, "gives": [{"item": "oteryn:item.tibia.i2853", "quantity": 1}]})
}

/// `base` with the value at the JSON pointer `path` replaced.
fn with(mut base: Value, path: &str, value: Value) -> TestResult<Value> {
    *base.pointer_mut(path).ok_or("no such document field")? = value;
    Ok(base)
}

/// `base` with one more step before step `index`.
fn insert(mut base: Value, index: usize, step: Value) -> TestResult<Value> {
    base["steps"]
        .as_array_mut()
        .ok_or("steps")?
        .insert(index, step);
    Ok(base)
}

fn without(mut base: Value, index: usize) -> TestResult<Value> {
    base["steps"].as_array_mut().ok_or("steps")?.remove(index);
    Ok(base)
}

fn check(document: &Value, facts: &Facts, items: &ContentActivationController) -> TestResult {
    validate(&parse("test", document)?, facts, items)
}

#[test]
fn quest_journey_documents_refuse_weak_documents() -> TestResult {
    let (facts, items) = (Facts::load()?, documents::items()?);
    check(&geomancer(), &facts, &items)?;
    check(&survey(), &facts, &items)?;
    let walk = |reach: u16| {
        let walk = json!({"walk": [32418, 32017, -7], "reach": reach});
        with(geomancer(), "/steps/0", walk)
    };
    check(&walk(0)?, &facts, &items)?;
    // The way to the chest and the chest are this whole quest.
    let shaman = only_claim(
        "oteryn:quest.orc_shaman_quest",
        "journey",
        [33089, 32030, -9],
    );
    check(&shaman, &facts, &items)?;
    let mut rapier = only_claim("oteryn:quest.rapier_quest", "journey", [32099, 32198, -9]);
    rapier["end"]["completes"] = json!(true);
    check(&rapier, &facts, &items)?;
    check(&hydra(), &facts, &items)?;
    check(&billy(), &facts, &items)?;
    check(&newhaven(), &facts, &items)?;
    let opening = json!({"say": "pan", "reply": "Did you find a pan for me?"});
    check(&island(json!({"step": "west"})), &facts, &items)?;
    let finish = |reach: u16| island(json!({"walk": [32349, 32856, -7], "reach": reach}));
    check(&finish(0), &facts, &items)?;
    let dragon = |level: u32| {
        let cell = [33233, 32280, -12];
        at_level(
            only_claim("oteryn:quest.darashia_dragon_quest", "journey", cell),
            level,
        )
    };
    check(&dragon(40), &facts, &items)?;
    let cache = json!([32456, 32008, -13]);
    let mut unknown_field = geomancer();
    unknown_field["skip_login"] = json!(true);
    let mut claimed_again = geomancer();
    claimed_again["end"]["again"] = json!("Thank you.");
    let talk = "/steps/1/talk";
    let weak = [
        (1, "unknown field", unknown_field),
        (
            1,
            "unknown step kind",
            insert(geomancer(), 1, json!({"wait": 5}))?,
        ),
        (
            1,
            "kill without a count",
            with(newhaven(), "/steps/1", json!({"kill": FOOTMAN}))?,
        ),
        (
            1,
            "no kill at all",
            with(newhaven(), "/steps/1/count", json!(0))?,
        ),
        (1, "answer to a second claim", claimed_again),
        (
            2,
            "last step is a kill",
            insert(geomancer(), 3, json!({"kill": FOOTMAN, "count": 1}))?,
        ),
        (
            3,
            "kill of a creature that the quest does not count",
            with(newhaven(), "/steps/1/kill", json!("oteryn:creature.rat"))?,
        ),
        (
            3,
            "more kills than the quest counts",
            with(newhaven(), "/steps/1/count", json!(21))?,
        ),
        (
            1,
            "two step kinds",
            with(
                geomancer(),
                "/steps/0",
                json!({"step": "west", "travel": cache}),
            )?,
        ),
        (
            1,
            "positive floor",
            with(geomancer(), "/start", json!([32419, 32017, 7]))?,
        ),
        (
            1,
            "unknown quest",
            with(geomancer(), "/quest", json!("oteryn:quest.no_such_quest"))?,
        ),
        (
            1,
            "journey of a quest without a definition",
            with(survey(), "/coverage", json!("journey"))?,
        ),
        (
            1,
            "unknown NPC",
            with(survey(), "/steps/1/npc", json!("oteryn:npc.nobody"))?,
        ),
        (1, "NPC without a cell", with(survey(), "/npcs", json!({}))?),
        (
            1,
            "unknown item",
            with(
                geomancer(),
                "/steps/2/gives/0/item",
                json!("oteryn:item.tibia.none"),
            )?,
        ),
        (
            1,
            "track of another quest",
            with(geomancer(), "/end/tracks", json!({SURVEY_TRACK: 1}))?,
        ),
        (
            1,
            "more words than one second takes",
            with(
                billy(),
                "/steps/1/after",
                json!([opening, opening, opening]),
            )?,
        ),
        (
            1,
            "words before a talk left empty",
            with(billy(), "/steps/1/after", json!([]))?,
        ),
        (
            1,
            "unknown carried item",
            with(billy(), "/carries/0/item", json!("oteryn:item.tibia.none"))?,
        ),
        (
            7,
            "carried item that nothing asks for",
            with(billy(), "/carries/0/item", json!("oteryn:item.tibia.i2853"))?,
        ),
        (
            7,
            "carried reward of the quest",
            with(billy(), "/carries/0/item", json!("oteryn:item.tibia.i7876"))?,
        ),
        (
            7,
            "carried item with a state",
            with(
                billy(),
                "/carries/0",
                json!({"item": "oteryn:item.tibia.i3466", "quantity": 1, "text": "Mine."}),
            )?,
        ),
        (2, "last step is a walk", without(geomancer(), 2)?),
        (2, "last walk only comes near the finish", finish(1)),
        (
            2,
            "last use without completion",
            with(hydra(), "/end/completes", json!(false))?,
        ),
        (2, "last step is a take", without(hydra(), 2)?),
        (
            2,
            "last walk runs a callback that does not complete",
            without(without(hydra(), 2)?, 1)?,
        ),
        (
            3,
            "take of an item that nothing asks for",
            with(
                hydra(),
                "/steps/1/gives/0/item",
                json!("oteryn:item.tibia.i2853"),
            )?,
        ),
        (
            3,
            "take from another place",
            with(hydra(), "/steps/1/take", json!([33003, 32664, -3]))?,
        ),
        (
            2,
            "last talk is refused",
            with(survey(), "/steps/1/expect", json!("rejected"))?,
        ),
        (
            3,
            "claim of nothing",
            with(geomancer(), "/steps/2/claim", json!([32457, 32008, -13]))?,
        ),
        (
            3,
            "claim of another quest",
            with(geomancer(), "/steps/2/claim", json!([32500, 32175, -14]))?,
        ),
        (3, "unknown words", with(survey(), talk, json!("hello"))?),
        (
            4,
            "one claim of three",
            only_claim(
                "oteryn:quest.ghoul_room_quest",
                "journey",
                [32500, 32175, -14],
            ),
        ),
        (5, "entry left out", without(geomancer(), 0)?),
        (5, "walk that only comes near the entry", walk(1)?),
        (
            5,
            "blocked entry",
            with(
                geomancer(),
                "/steps/0",
                json!({"step": "west", "expect": "blocked"}),
            )?,
        ),
        (
            5,
            "claim without the shovel hole that starts the quest",
            only_claim(
                "oteryn:quest.dead_archer_quest",
                "journey",
                [32514, 32303, -10],
            ),
        ),
        (
            5,
            "claim without the NPC dialogue of the source",
            only_claim(
                "oteryn:quest.beggar_outfits_quest",
                "journey",
                [33167, 31600, -15],
            ),
        ),
        (
            6,
            "start on the entry",
            with(geomancer(), "/start", json!([32418, 32017, -7]))?,
        ),
        (
            6,
            "start at the cache",
            with(geomancer(), "/start", json!([32455, 32009, -13]))?,
        ),
        (
            6,
            "travel to the inspection",
            insert(survey(), 1, json!({"travel": [32518, 32489, -1]}))?,
        ),
        (
            7,
            "travel in a journey",
            insert(geomancer(), 1, json!({"travel": [32419, 32017, -7]}))?,
        ),
        (
            7,
            "seed in a journey",
            insert(geomancer(), 0, json!({"seed": {STAG_TRACK: 13}}))?,
        ),
        (
            7,
            "seed of the quest itself",
            with(survey(), "/steps/0/seed", json!({SURVEY_TRACK: 2}))?,
        ),
        (
            7,
            "seed that no callback requires",
            with(survey(), "/steps/0/seed", json!({GEOMANCER_TRACK: 1}))?,
        ),
        (
            8,
            "claim without gives",
            with(geomancer(), "/steps/2/gives", json!([]))?,
        ),
        (
            8,
            "take without gives",
            with(hydra(), "/steps/1/gives", json!([]))?,
        ),
        (
            8,
            "nothing earned",
            with(survey(), "/end/completes", json!(false))?,
        ),
        (
            9,
            "one claim twice",
            insert(geomancer(), 2, claim([32456, 32008, -13]))?,
        ),
        (
            10,
            "level 25 left out",
            only_claim("oteryn:quest.draconia_quest", "slice", [32803, 31582, -2]),
        ),
        (10, "level below the quest", dragon(39)),
        (10, "level above the quest", dragon(41)),
        (
            10,
            "level of a quest without one",
            at_level(geomancer(), 40),
        ),
        (10, "level of the fixture", at_level(geomancer(), 1)),
    ];
    for (rule, case, document) in weak {
        let Err(error) = check(&document, &facts, &items) else {
            return Err(format!("{case} was accepted").into());
        };
        let error = error.to_string();
        assert!(
            error.starts_with(&format!("rule {rule}: ")),
            "{case}: {error}"
        );
    }
    Ok(())
}

#[test]
fn quest_journey_documents_refuse_a_weak_set() -> TestResult {
    let document = |name: &str| parse(name, &geomancer());
    let same = check_set(&[document("one")?, document("two")?]);
    assert!(same.is_err_and(|error| error.to_string().starts_with("rule 9: ")));

    let names = (0..SLICES * 100)
        .map(|number| format!("quest_{number}"))
        .filter(|name| slice_of(name) == 0)
        .take(5);
    let mut crowded = names
        .map(|name| {
            let mut own = document(&name)?;
            own.quest = name;
            Ok(own)
        })
        .collect::<TestResult<Vec<Document>>>()?;
    let full = check_set(&crowded);
    assert!(full.is_err_and(|error| error.to_string().contains("choose another file name")));
    crowded.pop();
    check_set(&crowded)
}
