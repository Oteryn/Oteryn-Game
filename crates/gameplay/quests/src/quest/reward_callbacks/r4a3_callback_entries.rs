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
