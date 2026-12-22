use super::*;

const FILE: &str = "r4_d01_fixture.json";
const QUEST: &str = "oteryn:quest.fixture_death";
const TRACK: &str = "oteryn:quest-progress/fixture-death/count";
const EVENT: &str = "oteryn:quest-transition/fixture-death/credit";
const ENTRY: &str = r#"{
    "schema": 1,
    "runtime_enabled": true,
    "quest": "oteryn:quest.fixture_death",
    "tracks": [{"key":"oteryn:quest-progress/fixture-death/count","initial":0,"min":0,"max":1}],
    "rules": [{
        "creature":"oteryn:creature.dragon",
        "transition":"oteryn:quest-transition/fixture-death/credit",
        "effects":[{
            "track":"oteryn:quest-progress/fixture-death/count",
            "default":0,"from":{"kind":"eq","value":0},"set":1
        }],
        "room":null,
        "define_transition":true
    }]
}"#;

#[test]
fn r4a4_loads_entry_once_after_shared_documents() -> Result<(), String> {
    let shared = load_documents(&[])?;
    let loaded = load_documents(&[(FILE, ENTRY)])?;
    assert_eq!(loaded.len(), shared.len() + 1);
    for (actual, expected) in loaded.iter().zip(shared) {
        assert_eq!(actual.quest, expected.quest);
    }
    let entry = loaded.last().ok_or("missing per-entry death binding")?;
    assert_eq!(entry.quest, QUEST);
    assert_eq!(entry.rules[0].transition, EVENT);
    assert_eq!(entry.tracks[0].key, TRACK);
    Ok(())
}

#[test]
fn r4a4_rejects_invalid_death_entries() {
    let cases = [
        ("{".to_owned(), FILE),
        (ENTRY.replace("\"schema\": 1", "\"schema\": 2"), "disabled"),
        (
            ENTRY.replace("\"schema\": 1", "\"unexpected\": true, \"schema\": 1"),
            "unknown field",
        ),
        (
            ENTRY.replace("\"room\":null", "\"room\":null,\"reward\":true"),
            "unknown field",
        ),
        (
            ENTRY.replace("\"set\":1", "\"set\":1,\"unexpected\":0"),
            "unknown field",
        ),
        (
            ENTRY.replace("\"set\":1", "\"set\":1,\"add\":1"),
            "ambiguous source death effect",
        ),
    ];
    for (json, expected) in cases {
        let error = load_registry(&[(FILE, &json)]).err();
        assert!(
            error.is_some_and(|error| error.starts_with(FILE) && error.contains(expected)),
            "{json}"
        );
    }
}

#[test]
fn r4a4_rejects_death_entry_writers_claimed_by_shared_or_earlier_entries() -> Result<(), String> {
    let shared = load_registry(&[])?;
    let doc = shared.documents.first().ok_or("shared death document")?;
    let rule = doc.rules.first().ok_or("shared death rule")?;
    let track = doc.tracks.first().ok_or("shared death track")?;
    let cases = [
        (ENTRY.replace(QUEST, &doc.quest), "source death quest"),
        (
            ENTRY.replace(TRACK, &track.key),
            "duplicate source death track",
        ),
        (
            ENTRY.replace(EVENT, &rule.transition),
            "duplicate source death transition",
        ),
        (
            ENTRY.replace(EVENT, HARD_UNLOCK),
            "duplicate source death transition",
        ),
    ];
    for (json, expected) in cases {
        let error = load_registry(&[(FILE, &json)]).err();
        assert!(
            error.is_some_and(|error| error.starts_with(FILE) && error.contains(expected)),
            "{json}"
        );
    }

    let different_quest = ENTRY.replace(QUEST, "oteryn:quest.fixture_death_2");
    let cases = [
        (ENTRY.to_owned(), "source death quest"),
        (
            different_quest.replace(EVENT, "oteryn:quest-transition/fixture-death/other"),
            "duplicate source death track",
        ),
        (
            different_quest.replace(TRACK, "oteryn:quest-progress/fixture-death/other"),
            "duplicate source death transition",
        ),
    ];
    for (json, expected) in cases {
        let error = load_registry(&[(FILE, ENTRY), ("r4_d02_fixture.json", &json)]).err();
        assert!(
            error.is_some_and(|error| {
                error.starts_with("r4_d02_fixture.json") && error.contains(expected)
            }),
            "{json}"
        );
    }
    Ok(())
}

#[test]
fn r4a4_entry_extends_catalogue_and_refuses_existing_catalogue_claims() -> Result<(), String> {
    let base = super::super::loader::load_embedded_quest_state("r4a4-death")
        .map_err(|error| format!("{error:?}"))?;
    let registry = load_registry(&[(FILE, ENTRY)])?;
    let extended = extend_catalogue(base.catalogue().clone(), &registry)?;
    assert_eq!(extended.track(TRACK).ok_or("fixture track")?.quest, QUEST);
    assert_eq!(
        extended.transition(EVENT).ok_or("fixture event")?.quest,
        QUEST
    );
    assert_eq!(
        registry
            .rules
            .iter()
            .filter(|rule| rule.transition == EVENT)
            .count(),
        1
    );

    let trackless = ENTRY.replace(
        r#"[{"key":"oteryn:quest-progress/fixture-death/count","initial":0,"min":0,"max":1}]"#,
        "[]",
    );
    let repeated_transition = load_registry(&[(FILE, &trackless)])?;
    assert!(
        extend_catalogue(extended.clone(), &repeated_transition)
            .err()
            .is_some_and(|error| error.contains("source death transition conflict"))
    );
    assert!(
        extend_catalogue(extended, &registry)
            .err()
            .is_some_and(|error| error.contains("source death track conflict"))
    );
    Ok(())
}
