use super::*;
use serde_json::{Value, json};

fn source(callback: &Value) -> String {
    json!({"schema": 1, "callbacks": [callback]}).to_string()
}

#[test]
fn r4a3_callbacks_append_and_validate_both_entry_directories() -> Result<(), String> {
    let base = embedded_document(&[], &[])?;
    let mut claim = serde_json::to_value(
        base.callbacks
            .iter()
            .find(|c| c.world_claim.is_some())
            .ok_or("shared claim")?,
    )
    .map_err(|error| error.to_string())?;
    let mut npc = serde_json::to_value(
        base.callbacks
            .iter()
            .find(|c| c.world_claim.is_none() && c.carried_item.is_none())
            .ok_or("shared NPC callback")?,
    )
    .map_err(|error| error.to_string())?;
    let native_name = "r4_c01_claim.json";
    let npc_name = "r4_d01_dialogue.json";
    let duplicate_key = source(&claim);
    claim["key"] = json!("oteryn:quest-reward/r4a3-test-claim");
    let duplicate_claim = source(&claim);
    claim["world_claim"]["key"] = json!("oteryn:reward-claim.authored.r4a3-test");
    let native = source(&claim);

    npc["key"] = json!("oteryn:quest-reward/r4a3-test-npc");
    let duplicate_event = source(&npc);
    npc["npc"] = json!("oteryn:npc.r4a3_test");
    let dialogue = source(&npc);
    let loaded = embedded_document(&[(native_name, &native)], &[(npc_name, &dialogue)])?;
    assert_eq!(loaded.callbacks.len(), base.callbacks.len() + 2);
    assert_eq!(&loaded.callbacks[..base.callbacks.len()], &base.callbacks);
    assert_eq!(loaded.callbacks[base.callbacks.len()].key, claim["key"]);
    assert_eq!(loaded.callbacks[base.callbacks.len() + 1].key, npc["key"]);

    for invalid in [
        &*duplicate_key,
        &duplicate_claim,
        "{",
        r#"{"schema":2,"callbacks":[]}"#,
    ] {
        assert!(
            embedded_document(&[(native_name, invalid)], &[]).is_err(),
            "{invalid}"
        );
    }
    npc["unknown_effect"] = json!(true);
    for invalid in [&duplicate_event, &source(&npc)] {
        assert!(
            embedded_document(&[], &[(npc_name, invalid)]).is_err(),
            "{invalid}"
        );
    }
    claim["key"] = json!("oteryn:quest-reward/r4a3-test-other-claim");
    assert!(
        embedded_document(
            &[(native_name, &native)],
            &[("r4_d01_second.json", &source(&claim))]
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn entry_errors_name_the_entry_file() -> Result<(), String> {
    let base = embedded_document(&[], &[])?;
    let refused = |document: Value| {
        let error = embedded_document(&[], &[("r4_bad.json", &document.to_string())])
            .err()
            .ok_or("a broken entry was accepted")?;
        assert!(error.starts_with("r4_bad.json: "), "{error}");
        Ok::<_, String>(error)
    };
    let disguise = |key: &str, use_effect: u16| {
        json!({"schema": 1, "callbacks": [], "item_disguises": [{
            "key": key, "sources": ["wiki:Fixture"], "item": "oteryn:item.tibia.i3031",
            "use_text": "Used.", "restore_text": "", "use_effect": use_effect,
            "speech_type": 1, "appearance": 1,
            "track": "oteryn:quest-progress/r4a3-test/stage", "required": 1, "restore": null
        }]})
    };
    let good = disguise("quest.r4a3-test", 1).to_string();
    embedded_document(&[], &[("r4_good.json", &good)])?;
    let shipped = base.item_disguises.first().ok_or("shared disguise")?;
    for bad in [disguise("quest.r4a3-test", 0), disguise(&shipped.key, 1)] {
        let error = refused(bad)?;
        assert!(error.ends_with("invalid quest item disguises"), "{error}");
    }

    let track = base.tracks.first().ok_or("shared track")?;
    let error = refused(json!({"schema": 1, "callbacks": [], "tracks": [{
        "key": track.key, "quest": track.quest, "initial": 0, "min": 0, "max": 1,
        "sources": ["wiki:Fixture"]
    }]}))?;
    assert!(error.ends_with(&track.key), "{error}");

    // The closing validation reads the whole registry and names the entry by its row.
    let mut silent = serde_json::to_value(
        base.callbacks
            .iter()
            .find(|c| c.world_claim.is_none() && c.carried_item.is_none())
            .ok_or("shared NPC callback")?,
    )
    .map_err(|error| error.to_string())?;
    silent["key"] = json!("oteryn:quest-reward/r4a3-test-silent");
    silent["npc"] = json!("oteryn:npc.r4a3_test");
    silent["reply"] = json!([]);
    let error = refused(json!({"schema": 1, "callbacks": [silent]}))?;
    assert!(
        error.contains("oteryn:quest-reward/r4a3-test-silent"),
        "{error}"
    );
    Ok(())
}

#[test]
fn an_entry_cannot_answer_the_word_of_a_binding_row() -> Result<(), String> {
    use super::super::authored_bindings::{Bindings, embedded::shared_events as shared};

    let [bindings, ..] = shared::shipped_documents();
    let (_, drift_watch) = bindings
        .1
        .iter()
        .find(|(name, _)| name.ends_with("/drift-watch.json"))
        .ok_or("Drift Watch binding")?;
    let source = Bindings::parse(drift_watch.as_bytes())?;
    let start = source
        .reward_callbacks()
        .find(|row| row.key == "oteryn:quest-reward/drift-watch-start")
        .ok_or("Drift Watch start")?;
    // A disjoint gate excuses only rows of one record, and naming the Quest of the binding does
    // not put the entry in its record.
    let mut entry = serde_json::to_value(start).map_err(|error| error.to_string())?;
    entry["key"] = json!("oteryn:quest-reward/r4a3-test-survey");
    for (field, value) in [("minimum", 2), ("maximum", 2), ("set", 3)] {
        entry["storage"][0][field] = json!(value);
    }
    let entry = self::source(&entry);
    let compose = |entries: &[(&str, &str)]| {
        let mut rows = embedded_document(&[], entries)?.callbacks;
        rows.extend(source.reward_callbacks().cloned());
        Ok::<_, String>(rows)
    };
    let shipped = compose(&[])?;
    let accepted = shared::shared_event_lines(&source, &[], &shipped);
    let entries = [("r4_survey.json", entry.as_str())];
    let extended = compose(&entries)?;
    let error = shared::refuse_shared_events(
        &source,
        &[],
        &extended,
        &accepted,
        &[bindings, ("npc-callbacks/", &entries)],
    )
    .err()
    .ok_or("a shared word was accepted")?;
    assert!(error.contains("npc-callbacks/r4_survey.json"), "{error}");
    assert!(error.contains("/drift-watch.json"), "{error}");
    Ok(())
}
