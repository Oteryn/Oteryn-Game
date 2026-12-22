use super::super::authored_bindings::{Bindings, embedded::shared_events as shared};
use super::load_callback_documents;

const BOUND: &str = "oteryn:quest-callback/secret-service-tbi-s4";

/// Compose the base rows and these entries with one shipped binding; return the refusal.
fn refusal(callbacks: &[(&str, &str)], counterparts: &[(&str, &str)]) -> Result<String, String> {
    let [bindings, ..] = shared::shipped_documents();
    let (_, document) = bindings
        .1
        .iter()
        .find(|(name, _)| name.ends_with("/secret-service-tbi.json"))
        .ok_or("Secret Service binding")?;
    let source = Bindings::parse(document.as_bytes())?;
    let compose = |callbacks: &[(&str, &str)], counterparts: &[(&str, &str)]| {
        let mut rows = load_callback_documents(callbacks, counterparts)?;
        rows.extend(source.world_callbacks().cloned());
        Ok::<_, String>(rows)
    };
    let shipped = compose(&[], &[])?;
    let accepted = shared::shared_event_lines(&source, &shipped, &[]);
    let extended = compose(callbacks, counterparts)?;
    let error = shared::refuse_shared_events(
        &source,
        &extended,
        &[],
        &accepted,
        &[
            bindings,
            ("world-callbacks/", callbacks),
            ("native-counterparts/", counterparts),
        ],
    )
    .err()
    .ok_or("a shared position was accepted")?;
    assert!(error.contains(BOUND), "{error}");
    assert!(error.contains("/secret-service-tbi.json"), "{error}");
    Ok(error)
}

#[test]
fn an_entry_cannot_use_the_position_of_a_binding_row() -> Result<(), String> {
    let entry = serde_json::json!({
        "schema": 1,
        "provenance": "authored",
        "callbacks": [{
            "key": "oteryn:quest-callback/authored-entry-test/inspect",
            "quest": "oteryn:quest.authored.entry_test",
            "trigger": "step_in",
            "selector": {
                "position": {"x": 32642, "y": 32733, "floor": -7},
                "unique": null, "action": null, "appearance": null
            },
            "lever": null,
            "reversible": false,
            "passages": [],
            "teleport": null,
            "storage": [{
                "track": "oteryn:quest-progress/entry-test/stage",
                "minimum": 1, "maximum": 1, "set": 2
            }],
            "offerings": [],
            "return_on_failure": false,
            "success_message": "Noted.",
            "requires_world_admission": true,
            "sources": ["oteryn-authored:content/quests/authored-recipes/entry-test.json"]
        }]
    })
    .to_string();
    let error = refusal(&[("r4_inspect.json", &entry)], &[])?;
    assert!(error.contains("world-callbacks/r4_inspect.json"), "{error}");
    Ok(())
}

#[test]
fn a_counterpart_cannot_move_a_listed_row_onto_a_binding_row() -> Result<(), String> {
    let counterpart = serde_json::json!({
        "schema": 1,
        "counterparts": [{
            "callback": "oteryn:quest-callback/ancient-tombs-mahrdis-room",
            "native": {
                "position": {"x": 32642, "y": 32733, "floor": -7},
                "ordinal": 0, "appearance": 417
            }
        }]
    })
    .to_string();
    let error = refusal(&[], &[("r4_move.json", &counterpart)])?;
    assert!(
        error.contains("native-counterparts/r4_move.json"),
        "{error}"
    );
    Ok(())
}
