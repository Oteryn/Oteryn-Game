use super::*;

const NAME: &str = "r4_objectives_test.json";

fn document(rows: &[serde_json::Value]) -> String {
    serde_json::json!({"schema": 1, "rows": rows}).to_string()
}

fn row() -> serde_json::Value {
    serde_json::json!({
        "kind": "objective",
        "transition": "oteryn:quest-transition/test/rat",
        "quest": "oteryn:quest.black_knight_quest",
        "phase_track": "oteryn:quest-progress/test/phase",
        "phase_before": 1,
        "phase_after": 1,
        "creature": "oteryn:creature.rat",
        "counter": {"track": "oteryn:quest-progress/test/rats", "maximum": 2},
        "minimum": [1, 1, 7],
        "maximum": [2, 2, 7],
        "note": "source"
    })
}

#[test]
fn invalid_objective_documents_are_refused_with_their_file_name() -> Result<(), String> {
    parse(&[(NAME, &document(&[row()]))])?;
    let changed = |field: &str, value: serde_json::Value| {
        let mut row = row();
        row[field] = value;
        row
    };
    for rows in [
        vec![],
        vec![changed("area", "tower".into())],
        vec![changed("kind", "unknown".into())],
        vec![changed("transition", "oteryn:quest-reward/rat".into())],
        vec![changed(
            "phase_track",
            "oteryn:quest.black_knight_quest".into(),
        )],
        vec![changed(
            "counter",
            serde_json::json!({"track": "oteryn:quest-progress/test/rats", "maximum": 0}),
        )],
        vec![changed("minimum", serde_json::json!([3, 1, 7]))],
        vec![changed("phase_after", 2.into())],
        vec![changed("phase_track", PHASE.into())],
        vec![changed("quest", QUEST.into())],
        vec![row(), changed("creature", "oteryn:creature.bat".into())],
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
fn a_second_file_appends_its_objective_rows() -> Result<(), String> {
    let mut second = row();
    second["transition"] = "oteryn:quest-transition/test/bat".into();
    let table = parse(&[
        ("r4_first.json", &document(&[row()])),
        (NAME, &document(&[second])),
    ])?;
    let order: Vec<_> = table.objectives.iter().map(|row| row.transition).collect();
    assert_eq!(
        order,
        [
            "oteryn:quest-transition/test/rat",
            "oteryn:quest-transition/test/bat"
        ]
    );
    Ok(())
}

// The other tests iterate these lists, so an empty one would prove nothing.
#[test]
fn every_shipped_objective_list_has_rows() -> Result<(), String> {
    check()?;
    assert!(!get().objectives.is_empty() && !get().party_hunts.is_empty());
    Ok(())
}
