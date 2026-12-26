use super::*;

#[test]
fn equipment_admission_requires_the_live_head_or_necklace_slot() -> Result<(), NpcRuleError> {
    for (required_slot, required_item) in [
        ("head", "oteryn:item.tibia.i5461"),
        ("necklace", "oteryn:item.tibia.i3083"),
    ] {
        let source = format!("{SOURCE_PIN}data/npclib/npc.lua:13");
        let data = serde_json::json!({
        "schema":1,"quest":"oteryn:quest.equipment_fixture",
        "tracks":[{"key":"oteryn:quest-progress/equipment_fixture/stage",
            "quest":"oteryn:quest.equipment_fixture","initial":0,"min":0,"max":1,"sources":[source]}],
        "rules":[{"key":"oteryn:quest-npc/equipment_fixture/accept",
            "quest":"oteryn:quest.equipment_fixture","npc":"oteryn:npc.fixture","trigger":"say",
            "keywords":["mission"],"guards":[{"kind":"equipped","slot":required_slot,"item":required_item}],
            "effects":[{"kind":"set","track":"oteryn:quest-progress/equipment_fixture/stage","value":1}],
            "reply":["Accepted."],"sources":[source]}]
    }).to_string();
        let catalog = NpcRuleCatalog::from_json_documents(&[&data])?;
        let tracks = BTreeMap::new();
        let outfits = BTreeMap::new();
        for (slot, item, expected) in [
            (None, required_item, false),
            (Some("armor"), required_item, false),
            (Some(required_slot), "oteryn:item.tibia.i140", false),
            (Some(required_slot), required_item, true),
        ] {
            let mut inventory = NpcInventorySnapshot::default();
            inventory.items.insert(
                NpcItemKey {
                    item: required_item.into(),
                    subtype: None,
                },
                1,
            );
            if let Some(slot) = slot {
                inventory.equipped.insert(slot.into(), item.into());
            }
            let input = NpcRuleInput {
                npc: "oteryn:npc.fixture",
                trigger: NpcRuleTrigger::Say,
                message: "mission",
                player_name: None,
                topic: 0,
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
            assert_eq!(catalog.plan_equipped_storage(&input)?.is_some(), expected);
            assert!(catalog.plan_storage(&input).is_err());
        }
    }
    Ok(())
}
