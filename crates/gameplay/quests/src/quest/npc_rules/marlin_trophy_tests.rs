use super::*;

const SOURCE: &str = include_str!(
    "../../../../../../content/dialogues/quest-rules/quest-batch3-a-marlin_trophy.json"
);

#[test]
fn pemaret_old_source_requires_exact_custody() -> Result<(), Box<dyn std::error::Error>> {
    NpcRuleCatalog::from_json_documents(&[SOURCE])?;
    let mut document: serde_json::Value = serde_json::from_str(SOURCE)?;
    document["source_files"][0]["sha256"] = serde_json::json!("0".repeat(64));
    assert!(NpcRuleCatalog::from_json_documents(&[&serde_json::to_string(&document)?]).is_err());
    document["source_files"] = serde_json::json!([]);
    assert!(NpcRuleCatalog::from_json_documents(&[&serde_json::to_string(&document)?]).is_err());
    Ok(())
}

#[test]
fn pemaret_source_revision_cannot_authorize_another_quest() -> Result<(), Box<dyn std::error::Error>>
{
    let mut document: serde_json::Value = serde_json::from_str(SOURCE)?;
    let quest = "oteryn:quest.exchange_quests";
    document["quest"] = serde_json::json!(quest);
    for track in document["tracks"].as_array_mut().ok_or("tracks")? {
        track["quest"] = serde_json::json!(quest);
    }
    for rule in document["rules"].as_array_mut().ok_or("rules")? {
        rule["quest"] = serde_json::json!(quest);
    }
    assert!(NpcRuleCatalog::from_json_documents(&[&serde_json::to_string(&document)?]).is_err());
    Ok(())
}
