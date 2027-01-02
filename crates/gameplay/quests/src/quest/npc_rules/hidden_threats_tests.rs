use super::super::*;
const SOURCE: &str = include_str!(
    "../../../../../../content/dialogues/quest-rules/quest-batch3-c-hidden_threats.json"
);

#[test]
fn corym_programme_requires_every_exact_pinned_source() -> Result<(), Box<dyn std::error::Error>> {
    NpcRuleCatalog::from_json_documents(&[SOURCE])?;
    let mut document: serde_json::Value = serde_json::from_str(SOURCE)?;
    document["source_files"][0]["sha256"] = serde_json::json!("0".repeat(64));
    assert!(NpcRuleCatalog::from_json_documents(&[&serde_json::to_string(&document)?]).is_err());
    let mut document: serde_json::Value = serde_json::from_str(SOURCE)?;
    document["source_files"]
        .as_array_mut()
        .ok_or("files")?
        .pop();
    assert!(NpcRuleCatalog::from_json_documents(&[&serde_json::to_string(&document)?]).is_err());
    Ok(())
}

#[test]
fn corym_start_is_three_atomic_writes_and_never_rewinds_later_progress() -> Result<(), NpcRuleError>
{
    let catalogue = NpcRuleCatalog::from_json_documents(&[SOURCE])?;
    let inventory = NpcInventorySnapshot::default();
    let outfits = BTreeMap::new();
    let mut tracks = BTreeMap::new();
    for stage in [0, 5] {
        tracks.insert(
            "oteryn:quest-progress/quest/u11_50/hidden_threats/quest_line".into(),
            stage,
        );
        let input = NpcRuleInput {
            npc: "oteryn:npc.corym_ratter",
            trigger: NpcRuleTrigger::Say,
            message: "yes",
            player_name: None,
            topic: 1,
            tracks: &tracks,
            inventory: &inventory,
            now_epoch_seconds: 0,
            calendar_month: 1,
            premium_current: false,
            level: 0,
            vocation: "",
            sex: 0,
            outfits: &outfits,
        };
        let plan = catalogue
            .plan_storage(&input)?
            .ok_or_else(|| NpcRuleError::Invalid("start".into()))?;
        assert_eq!(plan.track_changes.len(), if stage == 0 { 3 } else { 2 });
        assert_eq!(plan.next_topic, 2);
        assert!(
            !plan
                .track_changes
                .iter()
                .any(|change| change.key.ends_with("/quest_line") && change.after < stage)
        );
    }
    Ok(())
}
