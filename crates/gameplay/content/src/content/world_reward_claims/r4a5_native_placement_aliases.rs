use super::*;

const SHARED: &str = r#"{"schema":1,"aliases":[]}"#;
const ENTRY: &str = r#"{"schema":1,"aliases":[{
    "claim":"oteryn:reward-claim.kv.mintwallincyclops",
    "expected_revision":"reward-claim-r1",
    "expected_source_uid":6138,
    "project_position":{"x":32591,"y":32097,"z":14},
    "appearance":2472,"ordinal":1,"sources":["Crystal startup chest table"]
}]}"#;
const NAME: &str = "r4_c01_mintwallincyclops.json";

#[test]
fn loads_entry_once_after_shared() -> Result<(), ClaimsError> {
    let shared = ENTRY
        .replace("mintwallincyclops", "other_claim")
        .replace("32591", "32592");
    let aliases = parse_entries(&shared, &[(NAME, ENTRY)])?;
    assert_eq!(aliases.len(), 2);
    assert_eq!(aliases[0].claim, "oteryn:reward-claim.kv.other_claim");
    assert_eq!(aliases[1].claim, "oteryn:reward-claim.kv.mintwallincyclops");
    Ok(())
}

#[test]
fn rejects_invalid_or_overlapping_entries() {
    let extra_field = ENTRY.replace("\"appearance\"", "\"grant\":1,\"appearance\"");
    let other_claim = ENTRY.replace("mintwallincyclops", "other_claim");
    let other_target = ENTRY.replace("32591", "32592");
    let wrong_version = ENTRY.replace(r#""schema":1"#, r#""schema":2"#);
    for invalid in ["{", SHARED, &extra_field, &wrong_version] {
        assert!(parse_entries(SHARED, &[(NAME, invalid)]).is_err());
    }
    for overlapping in [ENTRY, &other_claim, &other_target] {
        assert!(parse_entries(ENTRY, &[(NAME, overlapping)]).is_err());
        assert!(parse_entries(SHARED, &[(NAME, ENTRY), ("second.json", overlapping)]).is_err());
    }
}
