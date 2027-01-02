//! Opt-in exchanges keep legacy carried tools and their definition bytes unchanged.
use super::*;

#[test]
fn explicit_carried_exchange_keeps_exact_selection_and_bounded_costs() -> Result<(), String> {
    let source = load()?
        .into_iter()
        .find(|callback| callback.carried_item.is_some())
        .ok_or("legacy carried callback")?;
    let before = serde_json::to_value(&source).map_err(|error| error.to_string())?;
    assert!(
        before.get("carried_exchange").is_none(),
        "default is absent from existing definition bytes"
    );
    let mut exchange = source.clone();
    exchange.carried_exchange = true;
    exchange.outfit = None;
    exchange.outfits.clear();
    exchange.give = Some(ItemReward {
        text: None,
        additional: Vec::new(),
        premium: false,
        item: "oteryn:item.tibia.i3031".into(),
        count: 5,
        contents: vec![],
        backpack_outputs: vec![],
        key_number: None,
    });
    exchange.take.push(ItemAmount {
        fluid_subtype: None,
        item: "oteryn:item.tibia.i5901".into(),
        count: 1,
    });
    super::parse(&serde_json::json!({"schema":1,"callbacks":[exchange.clone()]}).to_string())?;
    for mutation in 0..6 {
        let mut invalid = exchange.clone();
        match mutation {
            0 => invalid.carried_exchange = false,
            1 => invalid.carried_item = None,
            2 => invalid.take.clear(),
            3 => invalid.take[0].count = 2,
            4 => invalid.give = None,
            _ => invalid.take.push(invalid.take[1].clone()),
        }
        assert!(
            super::parse(&serde_json::json!({"schema":1,"callbacks":[invalid]}).to_string())
                .is_err(),
            "invalid exchange mutation {mutation}"
        );
    }
    assert_eq!(
        serde_json::to_value(source).map_err(|error| error.to_string())?,
        before
    );
    Ok(())
}

#[test]
fn secret_service_packages_open_into_their_agent_tools() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("secret-service-packages")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = load_for(loaded.catalogue())?;
    for (agency, package, tool) in [
        ("tbi", "oteryn:item.tibia.i897", "oteryn:item.tibia.i9598"),
        ("cgb", "oteryn:item.tibia.i898", "oteryn:item.tibia.i9596"),
        ("avin", "oteryn:item.tibia.i899", "oteryn:item.tibia.i9594"),
    ] {
        let key = format!("oteryn:quest-reward/secret-service-package-{agency}");
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or_else(|| format!("{key} must be shipped"))?;
        assert!(loaded.catalogue().transition(&key).is_some());
        assert_eq!(callback.quest, "oteryn:quest.secret_service_quest");
        assert!(callback.carried_exchange && callback.per_occurrence_mint);
        assert_eq!(callback.carried_item.as_deref(), Some(package));
        assert_eq!(
            callback.take.as_slice(),
            &[ItemAmount {
                fluid_subtype: None,
                item: package.into(),
                count: 1,
            }]
        );
        assert_eq!(
            callback
                .give
                .as_ref()
                .map(|reward| (reward.item.as_str(), reward.count)),
            Some((tool, 1))
        );
    }
    Ok(())
}

#[test]
fn exchange_all_binds_rate_and_stack_size_to_the_rule() -> Result<(), String> {
    let mut callback = load()?
        .into_iter()
        .find(|row| row.key.ends_with("/qc-friends-soul-orbs"))
        .ok_or("cyclops exchange")?;
    assert!(callback.exact_take);
    let key = reward_rule_key(&callback)?;
    let limit = callback.exchange_all_stack_size.take().ok_or("limit")?;
    assert_ne!(key, reward_rule_key(&callback)?);
    callback.exchange_all_stack_size = Some(limit);
    let output = callback.give.as_mut().ok_or("bolts")?;
    assert_eq!(output.count, 3);
    output.count = 4;
    assert_ne!(key, reward_rule_key(&callback)?);
    Ok(())
}
