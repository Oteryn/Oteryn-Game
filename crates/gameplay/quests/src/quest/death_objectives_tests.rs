use super::*;
#[test]
fn merged_catalogue_retains_both_authored_and_questpc7_guardians() -> Result<(), String> {
    let objectives = load()?;
    for key in [
        "oteryn:quest-death/authored-anniversary-cyclops",
        "oteryn:quest-death/questpc7-hydra-guardian",
    ] {
        assert!(
            objectives
                .iter()
                .any(|row| row.key == key && row.guardian.is_some())
        );
    }
    // Wrath of the Emperor Payback adds the Zalamon terminal objective; Graveborn adds five
    // boss deaths and the Illuminator outfit two drops.
    // Five independent knight credits, Zelos, the three Cobra minibosses and Scarlett.
    // The joined quest lanes add four.
    assert_eq!(objectives.len(), 119 + 10 + 4);
    assert_eq!(
        objectives
            .iter()
            .filter(|row| row.key == "oteryn:quest-death/authored-smith-guardian")
            .count(),
        1
    );
    Ok(())
}
fn fixture(count: usize) -> Result<serde_json::Value, String> {
    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/questpc7-death-objectives.json"
    ))
    .map_err(|error| error.to_string())?;
    let rows: Vec<_> = (0..count)
        .map(|i| {
            let mut row = source["objectives"][0].clone();
            row["key"] = format!("oteryn:quest-death/catalogue-test-{i}").into();
            row
        })
        .collect();
    Ok(serde_json::json!({"schema":1,"objectives":rows}))
}
#[test]
fn static_catalogue_has_its_own_closed_bound() -> Result<(), String> {
    assert_eq!(
        parse(&fixture(MAX_OBJECTIVES)?.to_string())?.len(),
        MAX_OBJECTIVES
    );
    assert!(parse(&fixture(MAX_OBJECTIVES + 1)?.to_string()).is_err());
    Ok(())
}
#[test]
fn expanded_catalogue_preserves_every_spatial_credit_and_source_guard() -> Result<(), String> {
    for case in 0..9 {
        let mut document = fixture(2)?;
        match case {
            0 => document["schema"] = 2.into(),
            1 => document["objectives"][1]["key"] = document["objectives"][0]["key"].clone(),
            2 => document["objectives"][0]["required"] = 0.into(),
            3 => document["objectives"][0]["counter"] = document["objectives"][0]["stage"].clone(),
            4 => document["objectives"][0]["guardian"]["respawn_ms"] = 59_999.into(),
            5 => document["objectives"][0]["guardian"]["respawn_ms"] = 3_600_001.into(),
            6 => {
                document["objectives"][0]["maximum"]["x"] =
                    (document["objectives"][0]["minimum"]["x"]
                        .as_u64()
                        .ok_or("coordinate")?
                        + 65)
                        .into()
            }
            7 => document["objectives"][0]["sources"] = serde_json::json!([]),
            _ => document["objectives"][0]["maximum"]["floor"] = 1.into(),
        }
        assert!(parse(&document.to_string()).is_err(), "case {case}");
    }
    Ok(())
}
