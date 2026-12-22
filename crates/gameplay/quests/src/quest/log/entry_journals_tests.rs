use super::*;
use crate::quest::QuestTrack;
use serde_json::{Value, json};

const QUEST: &str = "oteryn:quest.authored.entry_test";
const TRACK: &str = "oteryn:quest-progress/entry-test/stage";
const NAME: &str = "r4_entry_test.json";

fn append(
    documents: &[(&str, &str)],
    state: &QuestStateCatalogue,
    journals: &mut Vec<QuestLogQuest>,
) -> Result<(), String> {
    super::append(documents, state, journals, &mut Vec::new()).map(|_| ())
}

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

/// A copy of `document()` with the texts of its mission replaced by `form`.
fn mission_with(form: &Value) -> Result<Value, String> {
    let mut document = document();
    let mission = document
        .pointer_mut("/journals/0/missions/0")
        .and_then(Value::as_object_mut)
        .ok_or("mission")?;
    mission.remove("stages");
    mission.extend(form.as_object().ok_or("form")?.clone());
    Ok(document)
}

fn journal_of(form: &Value) -> Result<QuestJournal, String> {
    let mut journals = Vec::new();
    let document = mission_with(form)?.to_string();
    append(&[(NAME, &document)], &state()?, &mut journals)?;
    Ok(journals.remove(0).missions.remove(0).journal)
}

#[test]
fn journal_mission_takes_one_text_or_pieces_for_its_whole_range() -> Result<(), String> {
    assert_eq!(
        journal_of(&json!({"text": "Look."}))?,
        QuestJournal::Fixed(JournalText::Text("Look.".into()))
    );
    let pieces = json!([
        {"text": "Seen: "},
        {"track": TRACK},
        {"text": "/2, "},
        {"percentage": {"track": TRACK, "total": 2}}
    ]);
    let lowered = JournalText::Template(vec![
        JournalPiece::Text("Seen: ".into()),
        JournalPiece::Track(TRACK.into()),
        JournalPiece::Text("/2, ".into()),
        JournalPiece::Percentage {
            track: TRACK.into(),
            total: 2,
        },
    ]);
    assert_eq!(
        journal_of(&json!({"pieces": pieces}))?,
        QuestJournal::Fixed(lowered.clone())
    );
    assert_eq!(
        journal_of(&json!({"stages": [
            {"value": 1, "pieces": pieces},
            {"value": 2, "text": "Seen."}
        ]}))?,
        QuestJournal::PerStage(BTreeMap::from([
            (1, lowered),
            (2, JournalText::Text("Seen.".into())),
        ]))
    );
    Ok(())
}

#[test]
fn journal_stage_can_state_that_it_shows_no_text() -> Result<(), String> {
    let text = |value: i64| (value, JournalText::Text("Look.".into()));
    assert_eq!(
        journal_of(&json!({"start_value": 0, "stages": [
            {"value": 0, "text": "Look."},
            {"value": 1, "blank": true},
            {"value": 2, "text": "Look."}
        ]}))?,
        QuestJournal::PerStage(BTreeMap::from([text(0), text(2)]))
    );
    // One value past the track: the mission stays open at the last value that the track holds.
    let open = json!({"end_value": 3, "stages": [
        {"value": 1, "text": "Look."},
        {"value": 2, "text": "Look."},
        {"value": 3, "blank": true}
    ]});
    assert_eq!(
        journal_of(&open)?,
        QuestJournal::PerStage(BTreeMap::from([text(1), text(2)]))
    );
    Ok(())
}

#[test]
fn invalid_journal_texts_are_refused_with_their_file_name() -> Result<(), String> {
    const ABSENT: &str = "oteryn:quest-progress/entry-test/absent";
    const FOREIGN: &str = "oteryn:quest-progress/other/stage";
    let stages = json!([{"value": 1, "text": "Look."}, {"value": 2, "text": "Seen."}]);
    let pieces = json!([{"track": TRACK}]);
    let refused = |form: &Value, reason: &str| {
        let error = journal_of(form).err().unwrap_or_default();
        assert!(
            error.starts_with(NAME) && error.contains(reason),
            "{form} {reason}: {error}"
        );
    };
    for form in [
        json!({}),
        json!({"text": "Look.", "pieces": pieces}),
        json!({"stages": stages, "text": "Look."}),
        json!({"stages": stages, "pieces": pieces}),
        json!({"stages": stages, "text": "Look.", "pieces": pieces}),
        json!({"stages": stages, "moves_from": QUEST}),
        json!({"text": "Look.", "moves_from": QUEST}),
        json!({"pieces": pieces, "moves_from": QUEST}),
        json!({"stages": [{"value": 1}, {"value": 2, "text": "Seen."}]}),
        json!({"stages": [
            {"value": 1, "text": "Look.", "pieces": pieces},
            {"value": 2, "text": "Seen."}
        ]}),
        json!({"stages": [
            {"value": 1, "blank": true, "text": "Look."},
            {"value": 2, "text": "Seen."}
        ]}),
        json!({"stages": [
            {"value": 1, "blank": true, "pieces": pieces},
            {"value": 2, "text": "Seen."}
        ]}),
        json!({"stages": [{"value": 1, "blank": false}, {"value": 2, "text": "Seen."}]}),
    ] {
        refused(&form, ONE_FORM);
    }
    for (form, reason) in [
        (json!({"text": " "}), "blank text"),
        (json!({"pieces": []}), "blank text"),
        (json!({"pieces": [{"text": " "}]}), "blank text"),
        (json!({"text": "x".repeat(1025)}), "InvalidMission"),
        (json!({"text": null}), "invalid type"),
        (json!({"pieces": null}), "invalid type"),
        (json!({"stages": null}), "invalid type"),
        (
            json!({"text": "Look.", "start_value": 2, "end_value": 1}),
            "InvalidMission",
        ),
        (json!({"text": "Look.", "end_value": 3}), "outside track"),
        (json!({"text": "Look.", "done_from": 0}), "done_from"),
        (json!({"text": "Look.", "done_from": 2}), "done_from"),
        (json!({"text": "Look.", "done_from": null}), "invalid type"),
        (json!({"moves_from": null}), "invalid type"),
        (json!({"moves_from": QUEST}), "no source mission"),
        (
            json!({"stages": [{"value": 1, "blank": true}, {"value": 2, "blank": true}]}),
            "no journal text",
        ),
        (
            json!({"end_value": 4, "stages": [
                {"value": 1, "text": "Look."},
                {"value": 2, "text": "Look."},
                {"value": 3, "blank": true},
                {"value": 4, "blank": true}
            ]}),
            "outside track",
        ),
    ] {
        refused(&form, reason);
    }
    for (piece, reason) in [
        (json!({"counter": TRACK}), "unknown variant"),
        (json!({"track": ABSENT}), "unknown journal track"),
        (json!({"track": FOREIGN}), "unknown journal track"),
        (
            json!({"percentage": {"track": ABSENT, "total": 2}}),
            "unknown journal track",
        ),
        (
            json!({"percentage": {"track": FOREIGN, "total": 2}}),
            "unknown journal track",
        ),
        (
            json!({"percentage": {"track": TRACK, "total": 0}}),
            "percentage total",
        ),
        (
            json!({"percentage": {"track": TRACK, "total": 3}}),
            "percentage total",
        ),
        (
            json!({"percentage": {"track": TRACK, "total": 2, "unknown": true}}),
            "unknown field",
        ),
    ] {
        let pieces = json!([piece]);
        refused(&json!({"pieces": pieces}), reason);
        refused(
            &json!({"stages": [
                {"value": 1, "pieces": pieces},
                {"value": 2, "text": "Seen."}
            ]}),
            reason,
        );
    }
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
        ("/journals/0/title", json!(""), "CapacityExceeded"),
        (
            "/journals/0/title",
            json!("x".repeat(129)),
            "CapacityExceeded",
        ),
        (
            "/journals/0/missions/0/stages/1/text",
            json!("x".repeat(1025)),
            "InvalidMission",
        ),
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
        (
            "/journals/0/missions/0/stages/1/text",
            json!(" "),
            "invalid journal stage",
        ),
        (
            "/journals/0/missions/0/stages",
            json!([{"value": 2, "text": "Seen."}]),
            "missing journal stage",
        ),
        (
            "/journals/0/missions/0/stages",
            json!([]),
            "missing journal stage",
        ),
        (
            "/journals/0/missions/0/start_value",
            json!(-1),
            "journal range outside track",
        ),
        (
            "/journals/0/missions/0/end_value",
            json!(i64::MAX),
            "journal range outside track",
        ),
        (
            "/journals/0/start/at_least",
            json!(3),
            "journal start outside track",
        ),
        (
            "/journals/0/start/at_least",
            json!(-1),
            "journal start outside track",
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

#[test]
fn journal_entry_replaces_only_an_unbound_source_journal_on_request() -> Result<(), String> {
    let state = state()?;
    let unbound = QuestLogQuest {
        key: QUEST.into(),
        title: "Entry Test".into(),
        kind: QuestLogKind::ScriptOnly,
        shown_in_quest_log: false,
        start: None,
        hide_when_completed: false,
        missions: Vec::new(),
    };
    let mut replacing = document();
    replacing["journals"][0]["replaces_source"] = json!(true);
    let replacing = replacing.to_string();

    let mut journals = vec![unbound.clone()];
    append(&[(NAME, &replacing)], &state, &mut journals)?;
    assert_eq!(journals.len(), 1);
    assert!(journals[0].shown_in_quest_log);
    assert_eq!(journals[0].start, Some((TRACK.into(), 1)));

    // Without the field the unbound journal stays and the row is refused.
    let mut journals = vec![unbound];
    let error = append(&[(NAME, &document().to_string())], &state, &mut journals)
        .err()
        .unwrap_or_default();
    assert!(error.contains("duplicate journal"), "{error}");

    // A row that replaces nothing keeps a stale claim about the source.
    let error = append(&[(NAME, &replacing)], &state, &mut Vec::new())
        .err()
        .unwrap_or_default();
    assert!(
        error.starts_with(NAME) && error.contains("no source journal to replace"),
        "{error}"
    );

    // A journal with a start or a mission is taken over only by the row that says so.
    let mut bound = Vec::new();
    append(&[(NAME, &document().to_string())], &state, &mut bound)?;
    let error = append(&[(NAME, &replacing)], &state, &mut bound.clone())
        .err()
        .unwrap_or_default();
    assert!(error.contains("duplicate journal"), "{error}");
    let mut replacing = document();
    replacing["journals"][0]["title"] = json!("Entry Test, retold");
    replacing["journals"][0]["replaces_bound_source"] = json!(true);
    let replacing = replacing.to_string();
    append(&[(NAME, &replacing)], &state, &mut bound)?;
    assert_eq!(bound.len(), 1);
    assert_eq!(bound[0].title, "Entry Test, retold");
    Ok(())
}

#[test]
fn journal_entry_that_misstates_what_it_replaces_is_refused() -> Result<(), String> {
    let state = state()?;
    let refused = |documents: &[(&str, &str)], journals: &[QuestLogQuest], reason: &str| {
        let error = append(documents, &state, &mut journals.to_vec())
            .err()
            .unwrap_or_default();
        assert!(
            error.starts_with(NAME) && error.contains(reason),
            "{reason}: {error}"
        );
    };
    let plain = document().to_string();
    let mut bound = Vec::new();
    append(&[(NAME, &plain)], &state, &mut bound)?;
    let mut unbound = bound.clone();
    unbound[0].start = None;
    unbound[0].missions.clear();

    let mut replacing = document();
    replacing["journals"][0]["replaces_bound_source"] = json!(true);
    let one = replacing.to_string();
    replacing["journals"][0]["replaces_source"] = json!(true);
    let both = replacing.to_string();
    refused(&[(NAME, &one)], &[], "no source journal to replace");
    refused(&[(NAME, &one)], &unbound, "duplicate journal");
    refused(&[(NAME, &both)], &bound, "no source journal to replace");
    refused(&[(NAME, &both)], &unbound, "no source journal to replace");
    // Another entry is not a source journal.
    refused(
        &[("r4_first.json", &plain), (NAME, &one)],
        &[],
        "duplicate journal",
    );
    Ok(())
}

#[test]
fn journal_entry_shows_a_part_of_its_parent_quest() -> Result<(), String> {
    const PART: &str = "oteryn:quest.authored.entry_part";
    let state = state()?;
    let excluded = |mission: Option<&str>| QuestLogExclusion {
        quest: PART.into(),
        mission: mission.map(Into::into),
        reason: "no admitted progress track",
    };
    let mut part = document();
    let row = part.pointer_mut("/journals/0").ok_or("journal")?;
    row["key"] = json!(PART);
    row["parent_quest"] = json!(QUEST);
    row["replaces_source"] = json!(true);
    row["missions"][0]["done_from"] = json!(1);

    // The part has no track of its own, so the source journal is excluded and has no definition.
    let mut journals = Vec::new();
    let mut exclusions = vec![excluded(None), excluded(Some("inspect"))];
    let rules = super::append(
        &[(NAME, &part.to_string())],
        &state,
        &mut journals,
        &mut exclusions,
    )?;
    assert_eq!(journals.len(), 1);
    assert_eq!(exclusions, [excluded(Some("inspect"))]);
    assert_eq!(
        rules,
        BTreeMap::from([(
            PART.into(),
            JournalRules {
                parent: Some(QUEST.into()),
                projected: false,
                done_from: BTreeMap::from([("Inspect".into(), 1)]),
            },
        )])
    );

    for (parent, reason) in [
        (json!(PART), "invalid parent quest"),
        (
            json!("oteryn:quest.authored.absent"),
            "invalid parent quest",
        ),
        (
            json!("oteryn:quest.authored.other"),
            "unknown journal track",
        ),
        (json!(null), "invalid type"),
    ] {
        part["journals"][0]["parent_quest"] = parent;
        let error = super::append(
            &[(NAME, &part.to_string())],
            &state,
            &mut Vec::new(),
            &mut vec![excluded(None)],
        )
        .err()
        .unwrap_or_default();
        assert!(
            error.starts_with(NAME) && error.contains(reason),
            "{reason}: {error}"
        );
    }
    Ok(())
}

#[test]
fn projected_journal_entry_shows_only_projected_tracks() -> Result<(), String> {
    let state = state()?;
    let [base, addon, _] = crystal_warlord::TRACKS;
    let mut projected = document();
    let row = projected.pointer_mut("/journals/0").ok_or("journal")?;
    row["projected"] = json!(true);
    row["start"]["track"] = json!(base);
    row["missions"] = json!([{
        "name": "Redeem", "track": addon, "start_value": 1, "end_value": 1, "text": "Redeemed."
    }]);
    let load = |document: &Value| {
        let mut journals = Vec::new();
        append(&[(NAME, &document.to_string())], &state, &mut journals).map(|()| journals)
    };
    assert_eq!(load(&projected)?[0].missions[0].track, addon);
    for (pointer, value, reason) in [
        (
            "/journals/0/projected",
            json!(false),
            "unknown journal track",
        ),
        (
            "/journals/0/start/track",
            json!(TRACK),
            "unknown journal track",
        ),
        (
            "/journals/0/missions/0/track",
            json!(TRACK),
            "unknown journal track",
        ),
        (
            "/journals/0/missions/0/end_value",
            json!(2),
            "outside track",
        ),
        (
            "/journals/0/parent_quest",
            json!("oteryn:quest.authored.other"),
            "invalid parent quest",
        ),
    ] {
        let mut bad = projected.clone();
        let (parent, field) = pointer.rsplit_once('/').ok_or(pointer)?;
        bad.pointer_mut(parent).ok_or(parent)?[field] = value;
        let error = load(&bad).err().unwrap_or_default();
        assert!(
            error.starts_with(NAME) && error.contains(reason),
            "{pointer}: {error}"
        );
    }
    Ok(())
}

#[test]
fn journal_mission_moves_out_of_a_source_journal() -> Result<(), String> {
    const OTHER: &str = "oteryn:quest.authored.other";
    let state = state()?;
    // Texts that an entry cannot state itself move as they are.
    let texts = QuestJournal::PerStage(BTreeMap::from([(1, JournalText::Text(String::new()))]));
    let mission = |name: &str, end_value: i64| QuestLogMission {
        name: name.into(),
        track: "oteryn:quest-progress/other/stage".into(),
        start_value: 1,
        end_value,
        journal: texts.clone(),
    };
    let source = |missions: Vec<QuestLogMission>| QuestLogQuest {
        key: OTHER.into(),
        title: "Other".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: None,
        hide_when_completed: false,
        missions,
    };
    let moving = mission_with(&json!({"moves_from": OTHER}))?.to_string();
    let mut journals = vec![source(vec![mission("Inspect", 2), mission("Stay", 2)])];
    append(&[(NAME, &moving)], &state, &mut journals)?;
    let [other, entry] = &journals[..] else {
        return Err("two journals".into());
    };
    assert_eq!(other.missions, [mission("Stay", 2)]);
    assert_eq!(entry.missions[0].track, TRACK);
    assert_eq!(entry.missions[0].journal, texts);

    for missions in [vec![mission("Stay", 2)], vec![mission("Inspect", 1)]] {
        let error = append(&[(NAME, &moving)], &state, &mut vec![source(missions)])
            .err()
            .unwrap_or_default();
        assert!(
            error.starts_with(NAME) && error.contains("no source mission"),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn embedded_journal_entries_load() -> Result<(), String> {
    let state = crate::quest::loader::load_embedded_quest_state("entry-journals")
        .map_err(|error| format!("{error:?}"))?;
    // The rows that replace a source journal need the source journals of the real load.
    let log = super::super::load_embedded_quest_log(&state)?.content;
    for key in [
        "oteryn:quest.authored.quarry_survey",
        "oteryn:quest.authored.windward_survey",
    ] {
        let journals = log.active().quests();
        assert!(journals.iter().any(|journal| journal.key == key), "{key}");
    }
    Ok(())
}
