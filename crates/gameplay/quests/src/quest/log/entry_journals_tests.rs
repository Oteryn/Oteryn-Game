use super::*;
use crate::quest::QuestTrack;
use serde_json::{Value, json};

const QUEST: &str = "oteryn:quest.authored.entry_test";
const TRACK: &str = "oteryn:quest-progress/entry-test/stage";
const NAME: &str = "r4_entry_test.json";

fn state() -> Result<QuestStateCatalogue, String> {
    let track = |key: &str, quest: &str| QuestTrack {
        key: key.into(),
        quest: quest.into(),
        initial: 0,
        min: 0,
        max: 2,
    };
    QuestStateCatalogue::new(
        "entry-journals",
        vec![
            track(TRACK, QUEST),
            track(
                "oteryn:quest-progress/other/stage",
                "oteryn:quest.authored.other",
            ),
        ],
        Vec::new(),
    )
    .map_err(|error| format!("{error:?}"))
}

fn document() -> Value {
    json!({"schema": 1, "journals": [{
        "key": QUEST,
        "title": "Entry Test",
        "kind": "storyline",
        "start": {"track": TRACK, "at_least": 1},
        "missions": [{
            "name": "Inspect",
            "track": TRACK,
            "start_value": 1,
            "end_value": 2,
            "stages": [{"value": 1, "text": "Look."}, {"value": 2, "text": "Seen."}]
        }]
    }]})
}

#[test]
fn journal_entry_registers_from_its_document_alone() -> Result<(), String> {
    let mut journals = Vec::new();
    append(&[(NAME, &document().to_string())], &state()?, &mut journals)?;
    assert_eq!(
        journals,
        [QuestLogQuest {
            key: QUEST.into(),
            title: "Entry Test".into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((TRACK.into(), 1)),
            hide_when_completed: false,
            missions: vec![QuestLogMission {
                name: "Inspect".into(),
                track: TRACK.into(),
                start_value: 1,
                end_value: 2,
                journal: QuestJournal::PerStage(BTreeMap::from([
                    (1, JournalText::Text("Look.".into())),
                    (2, JournalText::Text("Seen.".into())),
                ])),
            }],
        }]
    );
    Ok(())
}

#[test]
fn invalid_journal_entries_are_refused_with_their_file_name() -> Result<(), String> {
    let state = state()?;
    let refused = |document: &Value, journals: &mut Vec<QuestLogQuest>, reason: &str| {
        let error = append(&[(NAME, &document.to_string())], &state, journals)
            .err()
            .unwrap_or_default();
        assert!(
            error.starts_with(NAME) && error.contains(reason),
            "{reason}: {error}"
        );
    };
    for (pointer, value, reason) in [
        ("/schema", json!(2), "schema"),
        ("/journals/0/kind", json!("unknown"), "unknown variant"),
        (
            "/journals/0/start/track",
            json!("oteryn:quest-progress/entry-test/absent"),
            "unknown journal track",
        ),
        (
            "/journals/0/missions/0/track",
            json!("oteryn:quest-progress/other/stage"),
            "unknown journal track",
        ),
        (
            "/journals/0/missions/0/stages/1/value",
            json!(1),
            "invalid journal stage",
        ),
        (
            "/journals/0/missions/0/stages/1/value",
            json!(3),
            "invalid journal stage",
        ),
    ] {
        let mut bad = document();
        *bad.pointer_mut(pointer).ok_or(pointer)? = value;
        refused(&bad, &mut Vec::new(), reason);
    }
    for pointer in [
        "",
        "/journals/0",
        "/journals/0/start",
        "/journals/0/missions/0",
        "/journals/0/missions/0/stages/0",
    ] {
        let mut bad = document();
        bad.pointer_mut(pointer).ok_or(pointer)?["unknown"] = json!(true);
        refused(&bad, &mut Vec::new(), "unknown field");
    }

    let mut journals = Vec::new();
    append(&[(NAME, &document().to_string())], &state, &mut journals)?;
    refused(&document(), &mut journals, "duplicate journal");
    Ok(())
}
