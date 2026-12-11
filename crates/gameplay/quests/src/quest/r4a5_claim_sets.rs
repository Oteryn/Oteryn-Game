use super::*;

const SHARED: &str = r#"{"oteryn:quest.bear_room_quest":{"groups":[["kv/bear_chest1"]]}}"#;
const ENTRY: &str =
    r#"{"oteryn:quest.behemoth_quest":{"groups":[["kv/behemothquest1"]],"mint_only":true}}"#;
const NAME: &str = "r4_c01_behemoth_quest.json";

#[test]
fn loads_entry_once_alongside_shared() -> Result<(), String> {
    let declarations = parse_entries(SHARED, &[(NAME, ENTRY)])?;
    assert_eq!(declarations.len(), 2);
    assert!(declarations["oteryn:quest.behemoth_quest"].mint_only);
    Ok(())
}

#[test]
fn rejects_invalid_or_overlapping_entries() {
    let extra_field = ENTRY.replace("\"mint_only\"", "\"grant\":1,\"mint_only\"");
    let duplicate_key = format!(
        "{{{}, {}}}",
        &ENTRY[1..ENTRY.len() - 1],
        &ENTRY[1..ENTRY.len() - 1]
    );
    for invalid in ["{", &extra_field, &duplicate_key, "{}"] {
        assert!(parse_entries(SHARED, &[(NAME, invalid)]).is_err());
    }
    let same_quest = ENTRY.replace("behemoth_quest", "bear_room_quest");
    let same_claim = ENTRY.replace("kv/behemothquest1", "kv.bear_chest1");
    for overlapping in [&same_quest, &same_claim] {
        assert!(parse_entries(SHARED, &[(NAME, overlapping)]).is_err());
        assert!(parse_entries("{}", &[("first.json", SHARED), (NAME, overlapping)]).is_err());
    }
}

#[test]
fn rejects_reused_finish_events_and_member_transitions() {
    let with_finish = |document: &str, transition: &str| {
        document.replacen(
            r#""groups""#,
            &format!(
                r#""finish":{{"transition":"{transition}","minimum_tracks":{{"oteryn:quest-progress/test":1}}}},"groups""#
            ),
            1,
        )
    };
    let event = "oteryn:quest-callback/test/finish";
    let shared = with_finish(SHARED, event);
    let duplicate_finish = with_finish(ENTRY, event);
    assert!(parse_entries(&shared, &[(NAME, &duplicate_finish)]).is_err());

    let member = with_finish(ENTRY, "oteryn:quest-transition/kv/bear_chest1/chest");
    assert!(parse_entries(SHARED, &[(NAME, &member)]).is_err());
}
