use super::*;

/// Santiago looks at the armour slot (Crystal 201189f8 data-global/npc/santiago.lua:144-159): a
/// carried coat is not a worn one, and a lost coat is replaced.
#[test]
fn an_item_exchange_can_look_at_the_armour_slot() -> Result<(), NpcRuleError> {
    const COAT: &str = "oteryn:item.tibia.i3562";
    const TRACK: &str = "oteryn:quest-progress/equipment_fixture/stage";
    let source = format!("{SOURCE_PIN}data-global/npc/santiago.lua:144-159");
    let document = |slot: &str| {
        let rule = |name: &str, guards: serde_json::Value, effects: serde_json::Value| {
            serde_json::json!({"key":format!("oteryn:quest-npc/equipment_fixture/{name}"),
                "quest":"oteryn:quest.equipment_fixture","npc":"oteryn:npc.fixture",
                "trigger":"say","keywords":["yes"],"topics":[2],"guards":guards,
                "effects":effects,"reply":[name],"sources":[source]})
        };
        let coat = |op: &str| serde_json::json!({"kind":"item","item":COAT,"count":1,"op":op});
        serde_json::json!({
        "schema":1,"quest":"oteryn:quest.equipment_fixture",
        "tracks":[{"key":TRACK,"quest":"oteryn:quest.equipment_fixture",
            "initial":0,"min":0,"max":1,"sources":[source]}],
        "rules":[
            rule("worn", serde_json::json!([coat("ge"),
                {"kind":"equipped","slot":slot,"item":COAT}]),
                serde_json::json!([{"kind":"set","track":TRACK,"value":1},
                    {"kind":"set_topic","value":3}])),
            rule("carried", serde_json::json!([coat("ge")]),
                serde_json::json!([{"kind":"end_conversation","delay_ms":0}])),
            rule("lost", serde_json::json!([coat("lt")]),
                serde_json::json!([{"kind":"give_item","item":COAT,"count":1},
                    {"kind":"set_topic","value":3}]))
        ]})
        .to_string()
    };
    let catalog = NpcRuleCatalog::from_json_documents(&[&document("armor")])?;
    assert_eq!(
        catalog.item_exchange_keys("oteryn:npc.fixture"),
        Some(vec![COAT.to_owned()])
    );
    assert_eq!(
        catalog.equipped_requirements("oteryn:npc.fixture"),
        Some(BTreeMap::from([("armor".to_owned(), COAT.to_owned())]))
    );
    assert!(
        catalog
            .equipped_storage_requirements("oteryn:npc.fixture")
            .is_none()
    );
    let (tracks, outfits) = (BTreeMap::new(), BTreeMap::new());
    for (carried, worn, expected) in [
        (1, Some("armor"), "worn"),
        (1, Some("head"), "carried"),
        (1, None, "carried"),
        (0, None, "lost"),
    ] {
        let mut inventory = NpcInventorySnapshot::default();
        inventory.items.insert(
            NpcItemKey {
                item: COAT.into(),
                subtype: None,
            },
            carried,
        );
        if let Some(slot) = worn {
            inventory.equipped.insert(slot.into(), COAT.into());
        }
        let plan = catalog
            .plan_item_exchange(&NpcRuleInput {
                npc: "oteryn:npc.fixture",
                trigger: NpcRuleTrigger::Say,
                message: "yes",
                player_name: None,
                topic: 2,
                tracks: &tracks,
                inventory: &inventory,
                now_epoch_seconds: 0,
                calendar_month: 1,
                premium_current: false,
                level: 0,
                vocation: "",
                sex: 0,
                outfits: &outfits,
            })?
            .ok_or_else(|| NpcRuleError::Invalid(expected.into()))?;
        assert_eq!(
            plan.selected_rule_keys,
            [format!("oteryn:quest-npc/equipment_fixture/{expected}")]
        );
    }
    // The snapshot names no ring, so no owner admits a rule that asks for one.
    let ring = NpcRuleCatalog::from_json_documents(&[&document("ring")])?;
    assert!(ring.item_exchange_keys("oteryn:npc.fixture").is_none());
    Ok(())
}

/// Vulturenose opens the tavern to a player in the whole pirate disguise (Crystal 201189f8
/// data-global/npc/vulturenose.lua:56-68).
#[test]
fn the_pirate_disguise_of_vulturenose_has_an_owner() -> Result<(), NpcRuleError> {
    let required = NpcRuleCatalog::embedded()?
        .equipped_storage_requirements("oteryn:npc.vulturenose")
        .ok_or_else(|| NpcRuleError::Invalid("vulturenose".into()))?;
    let slots: Vec<_> = required.keys().map(String::as_str).collect();
    assert_eq!(slots, ["armor", "feet", "head", "legs"]);
    Ok(())
}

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

/// Emily and Dr. Merlay take a letter or pill the player may have lost.
#[test]
fn a_lost_merlay_letter_does_not_stop_the_exchange() -> Result<(), NpcRuleError> {
    const LETTER: &str = "oteryn:item.tibia.i21141";
    const LETTERS: &str = "oteryn:quest-progress/oramond/merlay/letters";
    let catalog = NpcRuleCatalog::embedded()?;
    assert!(
        catalog
            .item_exchange_keys("oteryn:npc.dr_merlay")
            .is_some_and(|keys| keys.iter().any(|key| key == "oteryn:item.tibia.i21142"))
    );
    let tracks = BTreeMap::from([(LETTERS.to_owned(), 5)]);
    let outfits = BTreeMap::new();
    for carried in [0, 1] {
        let mut inventory = NpcInventorySnapshot::default();
        inventory.items.insert(
            NpcItemKey {
                item: LETTER.into(),
                subtype: None,
            },
            carried,
        );
        let plan = catalog
            .plan_item_exchange(&NpcRuleInput {
                npc: "oteryn:npc.emily",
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
            })?
            .ok_or_else(|| NpcRuleError::Invalid("emily".into()))?;
        let taken = plan
            .effects
            .iter()
            .filter(|effect| {
                matches!(effect, NpcRuleEffect::TakeItem { item, optional: false, .. } if item == LETTER)
            })
            .count();
        assert_eq!(taken, usize::from(carried == 1));
        assert!(plan.effects.iter().any(
            |effect| matches!(effect, NpcRuleEffect::Set { track, value: 6 } if track == LETTERS)
        ));
    }
    Ok(())
}
