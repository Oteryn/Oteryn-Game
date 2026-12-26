use super::*;

const NAME: &str = "r4_mechanics_test.json";

fn document(rows: &[serde_json::Value]) -> String {
    serde_json::json!({"schema": 1, "rows": rows}).to_string()
}

fn ready() -> serde_json::Value {
    serde_json::json!({
        "kind": "ready_object",
        "callback": "oteryn:quest-callback/test/sign",
        "appearance": 1949
    })
}

fn list(keys: &[&str]) -> serde_json::Value {
    serde_json::json!({"kind": "key_list", "list": "threatened_dreams_npcs", "keys": keys})
}

#[test]
fn invalid_mechanic_documents_are_refused_with_their_file_name() -> Result<(), String> {
    let changed = |field: &str, value: serde_json::Value| {
        let mut row = ready();
        row[field] = value;
        row
    };
    let npcs = list(&["oteryn:npc.test"]);
    parse(&[(NAME, &document(&[ready(), npcs.clone()]))])?;
    for rows in [
        vec![],
        vec![ready(), changed("appearance", 1950.into())],
        vec![changed("kind", "unknown".into())],
        vec![changed("area", "tower".into())],
        vec![changed("callback", "oteryn:quest-reward/test".into())],
        vec![changed("appearance", 70_000.into())],
        vec![npcs.clone(), npcs],
        vec![list(&["oteryn:npc.test", "oteryn:npc.test"])],
        vec![list(&["oteryn:creature.rat"])],
    ] {
        let text = document(&rows);
        let error = parse(&[(NAME, &text)])
            .err()
            .ok_or_else(|| format!("accepted {text}"))?;
        assert!(error.starts_with(NAME), "{error}");
    }
    Ok(())
}

#[test]
fn a_missing_kind_or_list_is_refused() -> Result<(), String> {
    let table = parse(&[(NAME, &document(&[ready()]))])?;
    assert!(table.check_complete().is_err());
    let mut table = parse(R4_MECHANIC_TABLES)?;
    table.check_complete()?;
    table.lists.pop();
    assert!(table.check_complete().is_err());
    let mut table = parse(R4_MECHANIC_TABLES)?;
    table.rotten_flames.pop();
    assert!(table.check_complete().is_err());
    Ok(())
}

// Durable operations and callbacks address these rows by their number.
#[test]
fn numbered_rows_keep_their_order() -> Result<(), String> {
    check()?;
    let table = get();
    let flavors: Vec<_> = table.rotten_flames.iter().map(|row| row.flavor).collect();
    assert_eq!(flavors, ["Murcion", "Ichgahal", "Chagorz", "Vemiath"]);
    let trials: Vec<_> = table.lion_trials.iter().map(|row| row.item).collect();
    assert_eq!(
        trials,
        [
            "oteryn:item.tibia.i9634",
            "oteryn:item.tibia.i21389",
            "oteryn:item.tibia.i21466"
        ]
    );
    let orbs: Vec<_> = table
        .fire_feathered_orbs
        .iter()
        .map(|row| row.input)
        .collect();
    assert_eq!(
        orbs,
        [
            "oteryn:item.tibia.i3062",
            "oteryn:item.tibia.i21747",
            "oteryn:item.tibia.i21803"
        ]
    );
    Ok(())
}

#[test]
fn mechanic_keys_are_unique_across_documents() {
    let text = document(&[ready()]);
    let error = parse(&[(NAME, &text), ("second.json", &text)]).err();
    assert!(error.is_some_and(|e| e.contains("second.json") && e.contains("duplicate")));
}
