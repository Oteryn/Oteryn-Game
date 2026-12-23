use super::*;
use serde_json::{Value, json};

const NAME: &str = "r4_predecessor_test.json";
const PIRATE: &str = "oteryn:quest.authored.a_pirate_s_death_to_me";

fn knight() -> Value {
    json!({
        "quest": "oteryn:quest.black_knight_quest",
        "before_death_objective": {
            "objective": "oteryn:quest-death/black-knight",
            "tracks": ["oteryn:quest-progress/black-knight/kills"],
            "transitions": ["oteryn:quest-callback/black-knight-chamber"],
            "had_claim_set": true
        }
    })
}

fn document(rows: &[Value]) -> String {
    json!({"schema": 1, "rows": rows}).to_string()
}

fn changed(pointer: &str, value: Value) -> Result<Value, String> {
    let mut row = knight();
    *row.pointer_mut(pointer).ok_or("row field")? = value;
    Ok(row)
}

#[test]
fn invalid_predecessor_documents_are_refused_with_their_file_name() -> Result<(), String> {
    let pirate = json!({"quest": PIRATE, "binding": {"extends_stage": "s1"}});
    parse(&[(NAME, &document(&[knight(), pirate.clone()]))])?;
    let mut extra = knight();
    extra["sha256"] = "00".into();
    for rows in [
        vec![],
        vec![extra],
        vec![pirate.clone(), pirate],
        vec![json!({"quest": PIRATE})],
        vec![json!({"quest": PIRATE, "rules_without_completion": false})],
        vec![json!({"quest": "pirate", "rules_without_completion": true})],
        vec![json!({"quest": PIRATE, "binding": null})],
        vec![json!({"quest": PIRATE, "binding": "extends"})],
        vec![json!({"quest": PIRATE, "binding": {"extends_stage": ""}})],
        vec![json!({"quest": PIRATE, "before_quest_binding": {}})],
        vec![json!({"quest": PIRATE, "before_quest_binding": {"rewards": ["reward"]}})],
        vec![changed("/before_death_objective/tracks", json!([]))?],
        vec![changed(
            "/before_death_objective/tracks",
            json!([
                "oteryn:quest-progress/black-knight/kills",
                "oteryn:quest-progress/black-knight/kills"
            ]),
        )?],
        vec![changed(
            "/before_death_objective/transitions",
            json!(["chamber"]),
        )?],
        vec![changed(
            "/before_death_objective/objective",
            json!("knight"),
        )?],
    ] {
        let text = document(&rows);
        let error = parse(&[(NAME, &text)])
            .err()
            .ok_or_else(|| format!("accepted {text}"))?;
        assert!(error.starts_with(NAME), "{error}");
    }
    let row = document(&[knight()]);
    let error = parse(&[("r4_first.json", &row), (NAME, &row)])
        .err()
        .ok_or("accepted one Quest in two files")?;
    assert!(error.starts_with(NAME), "{error}");
    Ok(())
}

#[test]
fn a_predecessor_row_names_what_its_quest_has() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    verify(catalogue)?;
    let check = |row: Value| verify_rows(&parse(&[(NAME, &document(&[row]))])?, catalogue);
    check(knight())?;
    check(json!({"quest": PIRATE, "binding": {"extends_stage": "s1"}}))?;
    for row in [
        json!({"quest": "oteryn:quest.no_such_quest", "rules_without_completion": true}),
        json!({"quest": "oteryn:quest.marlin_trophy_quest", "binding": "extends_definition"}),
        json!({"quest": PIRATE, "binding": {"extends_stage": "no-such-stage"}}),
        changed(
            "/before_death_objective/tracks/0",
            json!("oteryn:quest-progress/berserker-treasure/kills"),
        )?,
        changed(
            "/before_death_objective/transitions/0",
            json!("oteryn:quest-callback/no-such-callback"),
        )?,
    ] {
        let error = check(row).err().ok_or("accepted a foreign predecessor")?;
        assert!(error.starts_with(NAME), "{error}");
    }
    Ok(())
}

#[test]
fn every_rebuilt_definition_is_accepted() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    for (quest, (name, row)) in rows()? {
        // This route keeps the NPC defaults instead of a rebuilt definition.
        if matches!(row.binding, Some(BindingRoute::KeepsNpcDefaults)) {
            continue;
        }
        assert!(
            loaded
                .catalogue()
                .predecessors
                .get(quest)
                .is_some_and(|accepted| !accepted.is_empty()),
            "{name}: {quest} has no predecessor"
        );
    }
    Ok(())
}
