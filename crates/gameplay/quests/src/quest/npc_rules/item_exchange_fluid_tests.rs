use super::*;

#[test]
fn rapanaio_preview_separates_fluids_but_loads_each_definition_once() -> Result<(), NpcRuleError> {
    let catalog = NpcRuleCatalog::load_embedded()?;
    let npc = "oteryn:npc.rapanaio";
    let definitions = catalog
        .item_exchange_keys(npc)
        .ok_or_else(|| NpcRuleError::Invalid("exchange inputs".into()))?;
    let inventory = catalog
        .optimistic_item_inventory(npc)
        .ok_or_else(|| NpcRuleError::Invalid("exchange preview".into()))?;
    let fluids = catalog
        .programs()
        .iter()
        .flat_map(|program| &program.document.rules)
        .filter(|rule| rule.npc == npc)
        .flat_map(|rule| &rule.effects)
        .filter_map(|effect| match effect {
            NpcRuleEffect::TakeItem {
                item,
                subtype: Some(subtype),
                ..
            } => Some(NpcItemKey {
                item: item.clone(),
                subtype: Some(*subtype),
            }),
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert!(fluids.len() > 1);
    for key in fluids {
        assert!(inventory.items.contains_key(&key));
        assert_eq!(
            definitions.iter().filter(|item| **item == key.item).count(),
            1
        );
    }
    Ok(())
}
