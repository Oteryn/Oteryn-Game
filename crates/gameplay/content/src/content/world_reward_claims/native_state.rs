//! Exact source choices for fluid contents and explicit one-charge rewards.
use super::*;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StateChoice {
    key: String,
    difference: String,
    uids: Vec<u64>,
    fluids: Vec<(usize, u16, u8)>,
    charges: Vec<(usize, u16)>,
    root_charge: Option<u16>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StateChoices {
    choices: Vec<StateChoice>,
}

static STATE_CHOICES: std::sync::LazyLock<Result<StateChoices, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/interactions/native-state-choices.json"
        ))
    });

#[test]
fn state_choices_loads() -> Result<(), &'static serde_json::Error> {
    let data = STATE_CHOICES.as_ref()?;
    assert!(!data.choices.is_empty());
    assert!(data.choices.iter().all(|choice| !choice.uids.is_empty()));
    Ok(())
}
pub(super) fn reconciled(definition: &serde_json::Map<String, Value>) -> bool {
    let key = definition
        .get("identity")
        .and_then(|v| v.get("key"))
        .and_then(Value::as_str);
    let Some(native) = definition.get("native_contents") else {
        return false;
    };
    let difference = native.get("source_difference").and_then(Value::as_str);
    let Some(StateChoice {
        uids,
        fluids,
        charges,
        root_charge,
        ..
    }) = STATE_CHOICES.as_ref().ok().and_then(|data| {
        data.choices.iter().find(|row| {
            Some(row.key.as_str()) == key && Some(row.difference.as_str()) == difference
        })
    })
    else {
        return false;
    };
    let Some(placements) = definition.get("placements").and_then(Value::as_array) else {
        return false;
    };
    let Some(recipes) = native.get("placements").and_then(Value::as_array) else {
        return false;
    };
    if placements.len() != uids.len() || recipes.len() != uids.len() {
        return false;
    }
    if !fluids.is_empty()
        && definition
            .get("source_variant")
            .and_then(|v| v.get("source_data"))
            != Some(&serde_json::json!({"status":"COMPLETE","missing":[]}))
    {
        return false;
    }
    let mut expected_holds = Vec::new();
    for (index, ((source, recipe), uid)) in placements.iter().zip(recipes).zip(uids).enumerate() {
        if recipe.get("unique_id").and_then(Value::as_u64) != Some(*uid)
            || !source["source_binding"]["legacy_unique_ids"]
                .as_array()
                .is_some_and(|ids| {
                    ids.iter()
                        .any(|v| v["server"] == "crystalserver" && v["unique_id"] == *uid)
                })
        {
            return false;
        }
        let Some(children) = recipe.get("contents").and_then(Value::as_array) else {
            return false;
        };
        if recipe.get("root_fluid_subtype").is_some() {
            return false;
        }
        if let Some(number) = root_charge {
            if recipe["root"]["key"] != format!("oteryn:item.tibia.i{number}")
                || recipe.get("root_charges_remaining").and_then(Value::as_u64) != Some(1)
            {
                return false;
            }
        } else if recipe.get("root_charges_remaining").is_some() {
            return false;
        }
        for (ordinal, child) in children.iter().enumerate() {
            let fluid = fluids.iter().find(|(i, _, _)| *i == ordinal);
            let charge = charges.iter().find(|(i, _)| *i == ordinal);
            match fluid {
                Some((_, number, subtype))
                    if child["item"]["key"] == format!("oteryn:item.tibia.i{number}")
                        && child["fluid_subtype"].as_u64() == Some(u64::from(*subtype)) => {}
                None if child.get("fluid_subtype").is_none() => {}
                _ => return false,
            }
            match charge {
                Some((_, number))
                    if child["item"]["key"] == format!("oteryn:item.tibia.i{number}")
                        && child["charges_remaining"].as_u64() == Some(1) => {}
                None if child.get("charges_remaining").is_none() => {}
                _ => return false,
            }
        }
        for (ordinal, number, _) in fluids {
            if children.get(*ordinal).is_none() {
                return false;
            }
            expected_holds.push(serde_json::json!({"category":"item","code":"ITEM_SEMANTICS_MISSING","item":format!("oteryn:item.tibia.i{number}"),"placement_index":index,"reason":"waiting","reward_field":"items","reward_index":ordinal}));
        }
        for (ordinal, _) in charges {
            if children.get(*ordinal).is_none() {
                return false;
            }
            expected_holds.push(serde_json::json!({"category":"source","code":"SOURCE_CHARGE_MISMATCH","placement_index":index,"reward_field":"items","reward_index":ordinal}));
        }
    }
    match definition.get("data_holds") {
        None => {
            root_charge.is_some()
                || (definition.get("readiness").and_then(Value::as_str) == Some("ready")
                    && recipes.iter().all(|recipe| {
                        recipe["root_text"].is_string()
                            || recipe["contents"].as_array().is_some_and(|children| {
                                children.iter().any(|child| child["text"].is_string())
                            })
                    }))
        }
        Some(Value::Array(holds)) => holds.is_empty() || holds == &expected_holds,
        _ => false,
    }
}

#[test]
fn premium_is_bound_per_chest_source() -> Result<(), Box<dyn std::error::Error>> {
    let shard: Value = serde_json::from_str(super::REWARD_CLAIM_SHARDS[0])?;
    let records = shard["records"].as_array().ok_or("reward claim records")?;
    for (key, expected) in [
        ("oteryn:reward-claim.kv.bananapremium", true),
        ("oteryn:reward-claim.kv.powerring1", false),
    ] {
        let definition = records
            .iter()
            .map(|record| &record["definition"])
            .find(|definition| definition["identity"]["key"] == key)
            .and_then(Value::as_object)
            .ok_or_else(|| format!("missing reward claim {key}"))?;
        let claim = super::candidate(definition, &|_| true)?
            .map_err(|reason| format!("{key}: {reason:?}"))?;
        assert_eq!(claim.requires_premium, expected, "{key}");
    }
    Ok(())
}
