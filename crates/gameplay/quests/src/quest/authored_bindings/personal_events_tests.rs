use super::*;
use serde_json::{Value, json};

const NAME: &str = "r4_event_test.json";
const QUEST: &str = "oteryn:quest.authored.kingsday_mini_world_change";
const HELPER: &str = "oteryn:quest.hive_native_shared";

fn document() -> Value {
    json!({"schema": 1, "rows": [{
        "quest": QUEST,
        "personal": {"unavailable": {"source": "crystal:storages.lua", "line": 7}},
        "counter_helper": HELPER,
        "offered_callbacks": ["oteryn:quest-reward/event-test/report"]
    }]})
}

fn refused(document: &Value) -> Result<String, String> {
    parse(&[(NAME, &document.to_string())])
        .err()
        .ok_or_else(|| format!("accepted {document}"))
}

#[test]
fn event_row_registers_from_its_document_alone() -> Result<(), String> {
    let text = document().to_string();
    let events = parse(&[(NAME, &text)])?;
    let (name, row) = events.get(QUEST).ok_or("event row")?;
    assert_eq!((events.len(), *name), (1, NAME));
    assert!(matches!(
        &row.personal,
        Personal::Unavailable(source) if source.line == 7
    ));
    assert_eq!(row.counter_helper.as_deref(), Some(HELPER));
    Ok(())
}

#[test]
fn invalid_event_documents_are_refused_with_their_file_name() -> Result<(), String> {
    let row = |field: &str, value: Value| {
        let mut changed = document();
        changed["rows"][0][field] = value;
        changed
    };
    let repeated = |field: &str, value: &str| {
        let mut changed = document();
        let mut second = changed["rows"][0].clone();
        second[field] = value.into();
        if let Some(rows) = changed["rows"].as_array_mut() {
            rows.push(second);
        }
        changed
    };
    let mut schema = document();
    schema["schema"] = 2.into();
    for (case, changed) in [
        ("schema", schema),
        ("no rows", json!({"schema": 1, "rows": []})),
        ("unknown field", row("reward", json!(1))),
        ("invalid Quest", row("quest", json!("kingsday"))),
        ("unknown policy", row("personal", json!("offered"))),
        (
            "unknown source field",
            row(
                "personal",
                json!({"unavailable": {"source": "x", "line": 1, "note": ""}}),
            ),
        ),
        (
            "empty source",
            row(
                "personal",
                json!({"shared_world_only": {"source": "", "line": 1}}),
            ),
        ),
        (
            "source without a line",
            row(
                "personal",
                json!({"unavailable": {"source": "x", "line": 0}}),
            ),
        ),
        ("null helper", row("counter_helper", Value::Null)),
        ("invalid helper", row("counter_helper", json!("hive"))),
        ("helper is an event", row("counter_helper", json!(QUEST))),
        (
            "repeated callback",
            row("offered_callbacks", json!(["oteryn:a", "oteryn:a"])),
        ),
        (
            "duplicate Quest",
            repeated("counter_helper", "oteryn:quest.other_helper"),
        ),
        ("duplicate helper", repeated("quest", "oteryn:quest.other")),
    ] {
        let error = refused(&changed)?;
        assert!(error.starts_with(NAME), "{case}: {error}");
    }
    let mut counter = row("personal", json!("counter"));
    parse(&[(NAME, &counter.to_string())])?;
    if let Some(row) = counter["rows"][0].as_object_mut() {
        row.remove("counter_helper");
    }
    assert!(refused(&counter)?.starts_with(NAME));
    Ok(())
}

#[test]
fn unknown_event_names_are_refused_by_the_loaded_catalogue() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    verify(catalogue)?;
    let refused = |field: &str, value: Value| {
        let mut changed = document();
        changed["rows"][0]["offered_callbacks"] = json!([]);
        changed["rows"][0][field] = value;
        let text = changed.to_string();
        verify_rows(&parse(&[(NAME, &text)])?, catalogue)
    };
    refused("quest", json!(QUEST))?;
    for (field, value) in [
        ("quest", json!("oteryn:quest.authored.no_such_event")),
        ("counter_helper", json!("oteryn:quest.no_such_helper")),
        (
            "offered_callbacks",
            json!(["oteryn:quest-reward/no-such-callback"]),
        ),
        // A callback of another Quest.
        (
            "offered_callbacks",
            json!(["oteryn:quest-reward/demon-wars/report"]),
        ),
    ] {
        let error = refused(field, value)
            .err()
            .ok_or("accepted an unknown name")?;
        assert!(error.starts_with(NAME), "{error}");
    }
    Ok(())
}

#[test]
fn shipped_events_keep_their_counters_and_offers() -> Result<(), String> {
    const HIVE: &str = "oteryn:quest.authored.hive_born_world_change";
    const DEEPLINGS: &str = "oteryn:quest.deeplings_worldchange";
    const DEEPLING_HELPER: &str = "oteryn:quest.deeplings_native_shared";
    for (quest, helper) in [(HIVE, HELPER), (DEEPLINGS, DEEPLING_HELPER)] {
        assert_eq!(counter_canonical_quest(helper), Some(quest));
        assert_eq!(counter_canonical_quest(quest), None);
        assert_eq!(counter_helper_quest(quest), Some(helper));
        assert_eq!(counter_helper_quest(helper), Some(helper));
    }
    assert_eq!(counter_helper_quest(QUEST), None);
    assert!(matches!(
        personal_event_profile(HIVE),
        Some(PersonalEventProfile::Unavailable { line: 1886, .. })
    ));
    let (_, demon_wars) = events()?
        .get("oteryn:quest.authored.demon_wars_world_change")
        .ok_or("Demon Wars event")?;
    assert_eq!(
        demon_wars.offered_callbacks,
        [
            "oteryn:quest-reward/demon-wars/briefing",
            "oteryn:quest-reward/demon-wars/report"
        ]
    );
    Ok(())
}

thread_local! {
    /// Stands in for the parse error of a shipped document, on this test's thread only.
    static REFUSAL: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn refusal() -> Option<String> {
    REFUSAL.with_borrow(Clone::clone)
}

/// The empty revision fails the lowering, so only a check ahead of it names the document.
#[test]
fn an_invalid_document_refuses_both_quest_loads_before_lowering() -> Result<(), String> {
    use crate::quest::{
        authored_bindings::Bindings,
        loader::{
            QuestLoadError, load_embedded_quest_state, load_embedded_quest_state_with_bindings,
        },
    };

    let refused = parse(&[(NAME, "{}")]).err().ok_or("accepted {}")?;
    assert!(refused.starts_with(NAME), "{refused}");
    let bindings = Bindings::parse_documents(&[])?;
    REFUSAL.set(Some(refused.clone()));
    let errors = [
        load_embedded_quest_state("").err(),
        load_embedded_quest_state_with_bindings("", &bindings).err(),
    ];
    REFUSAL.set(None);
    for error in errors {
        assert_eq!(error, Some(QuestLoadError::Json(refused.clone())));
    }
    Ok(())
}
