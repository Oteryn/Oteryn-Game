use super::*;
#[test]
fn engclaim_m35_completion_document_refuses_missing_duplicate_and_unknown_members() {
    for text in [
        r#"{"oteryn:quest.test":{"groups":[],"mint_only":true}}"#,
        r#"{"oteryn:quest.test":{"groups":[[]],"mint_only":true}}"#,
        r#"{"oteryn:quest.test":{"groups":[["kv/a"],["kv/a"]],"mint_only":true}}"#,
        r#"{"oteryn:quest.test":{"groups":[["kv/a.b"],["kv/a/b"]],"mint_only":true}}"#,
        r#"{"oteryn:quest.test":{"groups":[["kv/a"]],"invented_grant":true}}"#,
        r#"{"oteryn:quest.test":{"groups":[["bad marker"]],"mint_only":true}}"#,
    ] {
        assert!(parse(text).is_err(), "{text}");
    }
}
#[test]
fn engclaim_m35_required_members_are_bound_without_changing_legacy_encoding() -> Result<(), String>
{
    let mut rule = CompletionSet {
        groups: vec![vec!["kv/a".into()], vec!["kv/b".into()]],
        mint_only: false,
        finish: None,
        required_progress: BTreeMap::new(),
    };
    assert_eq!(
        serde_json::to_string(&rule).map_err(|e| e.to_string())?,
        r#"{"groups":[["kv/a"],["kv/b"]]}"#
    );
    rule.mint_only = true;
    let original = member_transition("oteryn:quest.test", "kv/a", &rule)?;
    rule.groups[1].push("kv/c".into());
    assert_ne!(
        member_transition("oteryn:quest.test", "kv/a", &rule)?,
        original
    );
    Ok(())
}
