const OASIS_CLAIM: &str = "oteryn:reward-claim.quest.u8_2.the_thieves_guild_quest.reward_oasis";
const PAIRS: &[(&str, &str)] = &[
    (
        "l2-tome-children-1",
        "children_of_the_revolution.chest_tome_of_knowledge1",
    ),
    (
        "l2-tome-children-2",
        "children_of_the_revolution.chest_tome_of_knowledge2",
    ),
    (
        "l2-tome-frontier-1",
        "the_new_frontier.chest_tome_of_knowledge1",
    ),
    (
        "l2-tome-frontier-2",
        "the_new_frontier.chest_tome_of_knowledge2",
    ),
    (
        "l2-tome-knowledge-1",
        "tomes_of_knowledge.chest_tome_of_knowledge1",
    ),
    (
        "l2-tome-knowledge-2",
        "tomes_of_knowledge.chest_tome_of_knowledge2",
    ),
    (
        "l2-tome-knowledge-3",
        "tomes_of_knowledge.chest_tome_of_knowledge3",
    ),
    (
        "l2-tome-knowledge-4",
        "tomes_of_knowledge.chest_tome_of_knowledge4",
    ),
    ("l2-tome-top-tower", "tomes_of_knowledge.top_tower"),
];

use super::*;

#[test]
fn hunter_crossbow_native_cache_and_uid_share_one_claim_identity() -> Result<(), String> {
    const KEY: &str = "oteryn:quest-callback/hunter-elane-crossbow-chest";
    let callbacks = super::super::load()?;
    let callback = callbacks.iter().find(|row| row.key == KEY).ok_or(KEY)?;
    assert_eq!(legacy_world_source_unique(callback)?, Some(6191));
    let claim = legacy_world_claim(callback)?.ok_or("crossbow claim")?;
    assert_eq!(
        claim.key,
        "oteryn:reward-claim.quest.u7_8.hunter_outfits.elane_crossbow"
    );
    Ok(())
}

#[test]
fn oasis_action_and_crystal_uid_share_one_claim_identity() -> Result<(), String> {
    let callbacks = super::super::parse(OASIS_CALLBACKS)?;
    let [callback] = callbacks.as_slice() else {
        return Err("expected the exact Oasis callback".into());
    };
    assert_eq!(legacy_world_source_unique(callback)?, Some(6271));
    assert_eq!(
        legacy_world_claim(callback)?.ok_or("Oasis claim")?.key,
        OASIS_CLAIM
    );
    Ok(())
}

#[test]
fn nine_source_books_retain_their_once_identity_and_the_tenth_stays_independent()
-> Result<(), String> {
    let callbacks = super::super::load()?;
    let mut claimed = BTreeSet::new();
    for (callback_suffix, claim_suffix) in PAIRS {
        let key = format!("oteryn:quest-callback/{callback_suffix}");
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or(key)?;
        let proof = legacy_world_claim(callback)?.ok_or("legacy claim proof")?;
        assert_eq!(
            proof.key,
            format!("oteryn:reward-claim.quest.u8_54.{claim_suffix}")
        );
        assert_eq!(proof.revision, "reward-claim-r1");
        assert!(
            claimed.insert(&proof.key),
            "each source has its own once identity"
        );
    }
    assert_eq!(claimed.len(), 9);
    let tenth = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-callback/l2-tome-container")
        .ok_or("independent tenth book")?;
    assert!(legacy_world_claim(tenth)?.is_none());
    assert!(legacy_world_source_unique(tenth)?.is_none());
    Ok(())
}

#[test]
fn exact_world_sources_retain_the_canonical_crystal_uids() -> Result<(), String> {
    let callbacks = super::super::load()?;
    for (suffix, unique) in [
        ("children-1", 6289),
        ("children-2", 6291),
        ("frontier-1", 6287),
        ("frontier-2", 6288),
        ("knowledge-1", 6292),
        ("knowledge-2", 6293),
        ("knowledge-3", 6294),
        ("knowledge-4", 6295),
        ("top-tower", 6104),
    ] {
        let key = format!("oteryn:quest-callback/l2-tome-{suffix}");
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or(key)?;
        assert_eq!(legacy_world_source_unique(callback)?, Some(unique));
    }
    Ok(())
}

#[test]
fn a_changed_callback_cannot_borrow_or_escape_the_legacy_identity() -> Result<(), String> {
    let bindings = bind_all()?;
    for binding in bindings {
        for mutation in 0..9 {
            let mut changed = binding.callback.clone();
            match mutation {
                0 => changed.key.push_str("-alias"),
                1 => {
                    if let Some(native) = &mut changed.selector.native {
                        native.position.x += 1;
                    } else {
                        changed.selector.position.as_mut().ok_or("position")?.x += 1;
                    }
                }
                2 => {
                    if let Some(native) = &mut changed.selector.native {
                        native.ordinal += 1;
                    } else {
                        changed.selector.appearance =
                            Some(if changed.selector.appearance == Some(2472) {
                                2480
                            } else {
                                2472
                            });
                    }
                }
                3 => changed.quest.push_str("_alias"),
                4 => changed.storage.first_mut().ok_or("storage")?.set += 1,
                5 => changed.effects.item_reward.as_mut().ok_or("reward")?.count += 1,
                6 => changed.effects.item_reward_per_use = true,
                7 => changed.sources.clear(),
                _ => changed.effects.item_reward = None,
            }
            assert!(legacy_world_claim(&changed).is_err(), "mutation {mutation}");
            assert!(
                legacy_world_source_unique(&changed).is_err(),
                "source mutation {mutation}"
            );
        }
    }
    Ok(())
}

#[test]
fn missing_duplicate_or_changed_legacy_authority_fails_closed() -> Result<(), String> {
    let original: Value = serde_json::from_str(CLAIMS).map_err(|error| error.to_string())?;
    for mutation in 0..10 {
        let mut changed = original.clone();
        let records = changed["records"].as_array_mut().ok_or("records")?;
        let index = records
            .iter()
            .position(|row| {
                row["definition"]["identity"]["key"]
                    == "oteryn:reward-claim.quest.u8_54.the_new_frontier.chest_tome_of_knowledge1"
            })
            .ok_or("legacy Frontier claim")?;
        let definition = &mut records[index]["definition"];
        match mutation {
            0 => definition["claim"]["repeat"]["kind"] = "daily".into(),
            1 => definition["claim"]["per"] = "account".into(),
            2 => definition["readiness"] = "waiting_item_semantics".into(),
            3 => definition["placements"][0]["source_binding"]["project_position"]["x"] = 1.into(),
            4 => definition["placements"][0]["appearance_tibia_id"] = 2480.into(),
            5 => definition["placements"][0]["reward"]["items"][0]["count"] = 2.into(),
            6 => definition["placements"][0]["quest_transition"] = "unexpected-owner".into(),
            7 => definition["identity"]["revision"] = "changed".into(),
            8 => {
                records.remove(index);
            }
            _ => records.push(records[index].clone()),
        }
        assert!(
            bind(CALLBACKS, &changed.to_string()).is_err(),
            "mutation {mutation}"
        );
    }
    Ok(())
}

#[test]
fn legacy_sources_reject_unknown_fields_and_duplicate_authority() -> Result<(), String> {
    sources(PROFILES)?;
    let original: Value = serde_json::from_str(PROFILES).map_err(|e| e.to_string())?;
    for field in ["callback", "claim"] {
        let mut bad = original.clone();
        bad["paradox"]["bindings"][0][field] = original["books"]["bindings"][0][field].clone();
        assert!(sources(&bad.to_string()).is_err());
    }
    let mut bad = original;
    bad["books"]["bindings"][0]["unrecognized"] = true.into();
    assert!(sources(&bad.to_string()).is_err());
    Ok(())
}
