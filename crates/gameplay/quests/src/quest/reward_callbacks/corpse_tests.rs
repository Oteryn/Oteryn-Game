use super::*;

#[test]
fn corpse_sampling_requires_bounded_freshness_and_an_exact_species() -> Result<(), String> {
    let mut document: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/npc-callbacks/m13-rotworm-sample.json"
    )))
    .map_err(|e| e.to_string())?;
    let row = &mut document["callbacks"][0];
    row["carried_item"] = "oteryn:item.tibia.i17670".into();
    row["creature_target"] = "oteryn:creature.slug".into();
    row["corpse_target"] = serde_json::json!({"appearance":12526,"maximum_age_ms":10000});
    row["take"][0]["item"] = "oteryn:item.tibia.i17670".into();
    row["give"]["item"] = "oteryn:item.tibia.i17672".into();
    let original = parse(&document.to_string())?.remove(0);
    let binding = gated_binding(&original)?.ok_or("corpse terms must bind progress")?;
    document["callbacks"][0]["corpse_target"]["maximum_age_ms"] = 9999.into();
    assert_ne!(
        gated_binding(&parse(&document.to_string())?.remove(0))?,
        Some(binding)
    );
    for mutation in 0..5 {
        let mut invalid = document.clone();
        match mutation {
            4 => invalid["callbacks"][0]["corpse_target"]["minimum_age_ms"] = 9999.into(),
            0 => invalid["callbacks"][0]["corpse_target"]["maximum_age_ms"] = 0.into(),
            1 => invalid["callbacks"][0]["corpse_target"]["appearance"] = 0.into(),
            2 => invalid["callbacks"][0]["creature_target"] = serde_json::Value::Null,
            _ => invalid["callbacks"][0]["capture_creature"] = true.into(),
        }
        assert!(
            parse(&invalid.to_string()).is_err(),
            "invalid corpse terms {mutation}"
        );
    }
    Ok(())
}

#[test]
fn spirithunters_corpse_advance_requires_retained_selected_device() -> Result<(), String> {
    let mut doc: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/npc-callbacks/spirithunters.json"
    ))
    .map_err(|e| e.to_string())?;
    let callback = doc["callbacks"]
        .as_array_mut()
        .and_then(|rows| rows.iter_mut().find(|row| row["corpse_target"].is_object()))
        .ok_or("owning corpse callback")?;
    let valid = serde_json::json!({"schema":1,"tracks":[],"callbacks":[callback.clone()]});
    assert!(super::parse(&valid.to_string()).is_ok());
    for (field, value) in [
        ("present", serde_json::json!([])),
        (
            "take",
            serde_json::json!([{"item": "oteryn:item.tibia.i4050", "count":1}]),
        ),
        ("fresh_corpse", true.into()),
    ] {
        let mut rejected = valid.clone();
        rejected["callbacks"][0][field] = value;
        assert!(super::parse(&rejected.to_string()).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn remains_of_quest_bosses_outside_the_bestiary_keep_their_species() {
    for creature in [
        "boogey",
        "dirtbeard",
        "doctor_perhaps",
        "evil_mastermind",
        "mephiles",
        "monstor",
        "arthei",
        "boreth",
        "lersatio",
        "marziel",
        "the_collector",
    ] {
        assert!(
            super::reads_corpse_of(&format!("oteryn:creature.{creature}")),
            "{creature}"
        );
    }
    assert!(!super::reads_corpse_of("oteryn:creature.ferumbras"));
}
