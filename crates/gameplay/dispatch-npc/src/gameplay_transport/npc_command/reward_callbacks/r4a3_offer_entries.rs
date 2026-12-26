use super::*;

#[test]
fn r4a3_offers_append_and_refuse_invalid_or_claimed_events() -> Result<(), String> {
    let shared = r#"{"schema":1,"offers":[{
        "npc":"oteryn:npc.r4a3_test","keywords":["quest"],"topic":0,
        "next_topic":1,"storage":[],"reply":["Would you help?"]
    }]}"#;
    let entry = shared.replace("\"quest\"", "\"trade\"");
    let name = "r4_d01_dialogue.json";
    let base = parse(&[shared], &[]).ok_or("fixture shared offers")?;
    let loaded = parse(&[shared], &[(name, &entry)]).ok_or("fixture composed offers")?;
    assert_eq!(loaded.offers.len(), base.offers.len() + 1);
    assert!(
        loaded
            .offers
            .last()
            .is_some_and(|offer| offer.matches_keyword("trade"))
    );
    let overlap = shared.replace("Would you help?", "Can you help?");
    let unknown = entry.replace("\"schema\":1", "\"schema\":1,\"unknown\":true");
    for invalid in [
        shared,
        &overlap,
        &unknown,
        "{",
        r#"{"schema":2,"offers":[]}"#,
    ] {
        assert!(parse(&[shared], &[(name, invalid)]).is_none(), "{invalid}");
    }
    assert!(parse(&[shared], &[(name, &entry), ("r4_d01_other.json", &entry)]).is_none());
    Ok(())
}

#[test]
fn r4a3_offers_have_bounded_headroom_after_the_shared_catalogue() -> Result<(), String> {
    let shared = parse(SOURCES, &[]).ok_or("legacy offers")?;
    let required = MAX_OFFERS - shared.offers.len() + 1;
    let offers: Vec<_> = (0..required)
        .map(|topic| {
            serde_json::json!({
                "npc": "oteryn:npc.r4a3_test",
                "keywords": ["trade"],
                "topic": topic,
                "next_topic": 0,
                "storage": [],
                "reply": ["What would you like to trade?"],
            })
        })
        .collect();
    let entry = serde_json::json!({"schema": 1, "offers": offers}).to_string();
    let loaded = parse(SOURCES, &[("r4_d01_offers.json", &entry)]).ok_or("per-entry budget")?;
    assert_eq!(loaded.offers.len(), shared.offers.len() + required);
    Ok(())
}
