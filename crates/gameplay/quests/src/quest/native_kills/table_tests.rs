use super::*;

const NAME: &str = "r4_counters_test.json";

fn document(rows: &[serde_json::Value]) -> String {
    serde_json::json!({"schema": 1, "rows": rows}).to_string()
}

fn row() -> serde_json::Value {
    serde_json::json!({
        "kind": "counter",
        "transition": "oteryn:quest-transition/native-kills/test-rat",
        "creature": "oteryn:creature.rat",
        "quest": "oteryn:quest.black_knight_quest",
        "track": "oteryn:quest-progress/test/rats",
        "gate": "oteryn:quest-progress/test/phase",
        "maximum": 2,
        "note": "source"
    })
}

#[test]
fn invalid_counter_documents_are_refused_with_their_file_name() -> Result<(), String> {
    parse(&[(NAME, &document(&[row()]))])?;
    let changed = |field: &str, value: serde_json::Value| {
        let mut row = row();
        row[field] = value;
        row
    };
    for rows in [
        vec![],
        vec![changed("world_change", "grimvale".into())],
        vec![changed("kind", "unknown".into())],
        vec![changed("maximum", 0.into())],
        vec![changed("transition", "oteryn:quest-reward/rat".into())],
        vec![changed("creature", "oteryn:item.rat".into())],
        vec![changed("quest", "oteryn:creature.rat".into())],
        vec![changed("track", "oteryn:quest.black_knight_quest".into())],
        vec![changed("gate", "oteryn:quest-progress/a b".into())],
        vec![changed("settles_from", serde_json::json!([0, 1]))],
        vec![changed("kind", "phase_settlement".into())],
        vec![changed("kind", "fugue".into())],
        vec![changed(
            "death_area",
            serde_json::json!({"minimum": [2, 2, 7], "maximum": [1, 2, 7]}),
        )],
        vec![row(), changed("maximum", 3.into())],
    ] {
        let text = document(&rows);
        let error = parse(&[(NAME, &text)])
            .err()
            .ok_or_else(|| format!("accepted {text}"))?;
        assert!(error.starts_with(NAME), "{error}");
    }
    let text = document(&[row()]);
    let error = parse(&[("r4_first.json", &text), (NAME, &text)])
        .err()
        .ok_or("accepted one transition in two files")?;
    assert!(error.starts_with(NAME), "{error}");
    Ok(())
}

#[test]
fn a_flag_without_the_rule_that_reads_it_is_refused() -> Result<(), String> {
    for (fields, reason) in [
        (
            serde_json::json!({"organisms_task": true}),
            "organisms_task",
        ),
        (
            serde_json::json!({"kind": "great_dragon_hunt"}),
            "great_dragon_hunt",
        ),
        (
            serde_json::json!({
                "kind": "great_dragon_hunt", "credits_party": true, "authored_stage": true
            }),
            "authored_stage",
        ),
    ] {
        let mut row = row();
        for (field, value) in fields.as_object().ok_or("fields")? {
            row[field.as_str()] = value.clone();
        }
        let error = parse(&[(NAME, &document(&[row]))])
            .err()
            .ok_or_else(|| format!("accepted {fields}"))?;
        assert!(error.contains(reason), "{error}");
    }
    Ok(())
}

#[test]
fn a_second_file_appends_its_counter_rows() -> Result<(), String> {
    let mut second = row();
    second["transition"] = "oteryn:quest-transition/native-kills/test-bat".into();
    let table = parse(&[
        ("r4_first.json", &document(&[row()])),
        (NAME, &document(&[second])),
    ])?;
    let order: Vec<_> = table.counters.iter().map(|row| row.transition).collect();
    assert_eq!(
        order,
        [
            "oteryn:quest-transition/native-kills/test-rat",
            "oteryn:quest-transition/native-kills/test-bat"
        ]
    );
    Ok(())
}

// The other tests iterate these lists, so an empty one would prove nothing.
#[test]
fn every_shipped_counter_list_has_rows() -> Result<(), String> {
    check()?;
    let table = get();
    for rows in [
        table.counters.len(),
        table.fugue.len(),
        table.great_dragon_hunt.len(),
        table.phase_settlements.len(),
        table.credits_party.len(),
        table.organisms_tasks.len(),
    ] {
        assert_ne!(rows, 0);
    }
    Ok(())
}

#[test]
fn automatic_hunts_require_a_bounded_area_and_unique_claim() -> Result<(), String> {
    let mut hunt = row();
    hunt["unlock_claim"] = "oteryn:reward-claim.test".into();
    assert!(parse(&[(NAME, &document(&[hunt.clone()]))]).is_err());
    hunt["death_area"] = serde_json::json!({"minimum": [1, 2, 7], "maximum": [3, 4, 7]});
    let table = parse(&[(NAME, &document(&[hunt.clone()]))])?;
    assert_eq!(table.claims.len(), 1);
    let mut other = hunt.clone();
    other["transition"] = "oteryn:quest-transition/native-kills/another".into();
    assert!(parse(&[(NAME, &document(&[hunt, other]))]).is_err());
    Ok(())
}
