use super::*;

#[test]
fn reviewed_world_callback_documents_load() -> Result<(), String> {
    for source in [
        include_bytes!(
            "../../../../../../content/quests/authored-bindings/alawars_vault_journey.json"
        )
        .as_slice(),
        include_bytes!(
            "../../../../../../content/quests/authored-bindings/outlaw_camp_journey.json"
        )
        .as_slice(),
        include_bytes!(
            "../../../../../../content/quests/authored-bindings/paradox_tower_journey.json"
        )
        .as_slice(),
        include_bytes!(
            "../../../../../../content/quests/authored-bindings/thais_lighthouse_journey.json"
        )
        .as_slice(),
    ] {
        Bindings::parse(source)?;
    }
    crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    Ok(())
}

#[test]
fn koshei_carried_seal_needs_no_dialogue_keywords() -> Result<(), String> {
    let source = include_bytes!(
        "../../../../../../content/quests/authored-bindings/koshei_the_deathless_journey.json"
    );
    let bindings = Bindings::parse(source)?;
    let mut seal = bindings
        .reward_callbacks()
        .find(|callback| callback.key == "oteryn:quest-reward/koshei/tomb-seal")
        .ok_or("tomb seal")?
        .clone();
    assert_eq!(
        seal.reply,
        [
            "At least I have it back, my precious amulet. I am glad you didn't use it! I allow you to ....ahh....enter door ..... ahh"
        ]
    );
    let prior = crate::quest::authored_bindings::reply_predecessor::previous(&bindings.quests[0])?
        .ok_or("prior seal")?;
    assert_ne!(prior, bindings.quests[0]);
    assert!(seal.keywords.is_empty());
    assert!(seal.corpse_target.is_some());
    seal.take.clear();
    assert!(crate::quest::reward_callbacks::validate_callbacks(&[seal]).is_err());
    Ok(())
}

fn binding() -> Result<Bindings, String> {
    Bindings::parse(include_bytes!("fixtures/talk.json"))
}

fn canonical_inputs() -> Result<(Bindings, Value, Value), String> {
    let mut bindings = binding()?;
    let recipe = serde_json::json!({"stages":[{"key":"native","count":1}],"summary":"Canonical chosen fixture"});
    bindings.quests[0].recipe_sha256 =
        Sha256::digest(serde_json::to_vec(&recipe).map_err(|error| error.to_string())?)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
    let index = serde_json::json!({"schema":"OTERYN_FAMILY_INDEX/v1","family":"Quest","shards":["fixture-shard"],"record_count":1});
    let shard = serde_json::json!({"schema":"OTERYN_QUEST_TREE_SHARD/v1","family":"Quest","records":[{"definition":{
        "identity":{"key":bindings.quests[0].quest,"revision":"authored-r1"},"definition_profile":"oteryn_authored_v1",
        "data_complete":true,"missing_data":[{"code":"quest_native_lowering_missing"},{"code":"authored_trigger_and_delivery_bindings_missing"}],"recipe":recipe
    }}]});
    Ok((bindings, index, shard))
}

fn evidence(index: &Value, shard: &Value) -> Result<RecipeEvidence, String> {
    RecipeEvidence::from_documents(&index.to_string(), &[("fixture-shard", &shard.to_string())])
}

#[test]
fn imported_chosen_recipe_admission_preserves_original_source_holds() -> Result<(), String> {
    let (mut bindings, index, mut shard) = canonical_inputs()?;
    let quest = "oteryn:quest.in_service_of_yalahar_quest";
    bindings.quests[0].quest = quest.into();
    for stage in &mut bindings.quests[0].stages {
        let super::super::Trigger::NpcDialogue { callback, .. } = &mut stage.trigger else {
            return Err("expected NPC dialogue fixture".into());
        };
        callback.quest = quest.into();
    }
    let definition = &mut shard["records"][0]["definition"];
    definition["identity"]["key"] = quest.into();
    let recipe = definition["recipe"].take();
    let identity = definition["identity"].clone();
    definition
        .as_object_mut()
        .ok_or("definition")?
        .remove("definition_profile");
    definition
        .as_object_mut()
        .ok_or("definition")?
        .remove("data_complete");
    definition["missing_data"] = serde_json::json!([
        {"code":"reported_source_gap","field":"interactions_with_gaps","count":14},
        {"code":"quest_native_lowering_missing"}
    ]);
    definition["oteryn_recipe"] = serde_json::json!({
        "profile":"chosen_source_completion_v1",
        "chosen_data_complete":true,
        "source_fidelity":"ORIGINAL_HOLDS_PRESERVED",
        "payload":{"identity":identity,"recipe":recipe}
    });
    evidence(&index, &shard)?.verify(&bindings)?;
    for mutation in 0..5 {
        let mut refused = shard.clone();
        let definition = &mut refused["records"][0]["definition"];
        match mutation {
            0 => definition["oteryn_recipe"]["chosen_data_complete"] = false.into(),
            1 => definition["oteryn_recipe"]["profile"] = "unregistered_profile".into(),
            2 => {
                definition["oteryn_recipe"]["payload"]["identity"]["key"] =
                    "oteryn:quest.foreign".into()
            }
            3 => {
                definition["missing_data"] =
                    serde_json::json!([{"code":"chosen_recipe_data_missing"}])
            }
            _ => {
                definition["oteryn_recipe"]["payload"]["recipe"]["summary"] =
                    "Changed after binding".into()
            }
        }
        assert!(
            evidence(&index, &refused)
                .and_then(|proof| proof.verify(&bindings))
                .is_err(),
            "imported admission accepted mutation {mutation}"
        );
    }
    Ok(())
}

#[test]
fn talk_stage_callback_group_is_closed_and_part_of_the_catalogue() -> Result<(), String> {
    let original: Value = serde_json::from_str(include_str!("fixtures/talk.json"))
        .map_err(|error| error.to_string())?;
    let mut document = original.clone();
    let mut alternative = document["quests"][0]["stages"][0]["trigger"]["callback"].clone();
    alternative["key"] = "oteryn:quest-reward/authored-talk-alternative".into();
    alternative["npc"] = "oteryn:npc.palimuth".into();
    document["quests"][0]["stages"][0]["trigger"]["alternatives"] =
        serde_json::json!([alternative]);
    let bindings = Bindings::parse(document.to_string().as_bytes())?;
    assert_eq!(bindings.reward_callbacks().count(), 2);
    let base =
        crate::quest::QuestStateCatalogue::empty("talk-group-test").ok_or("content revision")?;
    let attached = bindings.attach(&base)?;
    assert!(
        attached
            .transition("oteryn:quest-reward/authored-talk-alternative")
            .is_some()
    );
    for callback in bindings.reward_callbacks() {
        let transition = attached
            .transition(&callback.key)
            .ok_or("registered TALK operation")?;
        crate::quest::admission_binding::validate_for_catalogue(&attached, transition, false)?;
        assert!(
            crate::quest::admission_binding::validate_for_catalogue(&attached, transition, true)
                .is_err()
        );
        let mut forged = transition.clone();
        forged.effects[0].effect = crate::quest::QuestEffectKind::Set(0);
        assert!(
            crate::quest::admission_binding::validate_for_catalogue(&attached, &forged, false)
                .is_err()
        );
        forged.key.push_str("-alias");
        assert!(
            crate::quest::admission_binding::validate_for_catalogue(&attached, &forged, false)
                .is_err()
        );
    }
    let before = Bindings::parse(original.to_string().as_bytes())?.attach(&base)?;
    assert_ne!(
        attached.definition_hash(&bindings.quests[0].quest),
        before.definition_hash(&bindings.quests[0].quest)
    );
    let mut duplicate = document.clone();
    duplicate["quests"][0]["stages"][0]["trigger"]["alternatives"][0]["key"] =
        document["quests"][0]["stages"][0]["trigger"]["callback"]["key"].clone();
    assert!(Bindings::parse(duplicate.to_string().as_bytes()).is_err());
    let mut foreign = document;
    foreign["quests"][0]["stages"][0]["trigger"]["alternatives"][0]["storage"][0]["track"] =
        "oteryn:quest-progress/foreign".into();
    assert!(Bindings::parse(foreign.to_string().as_bytes()).is_err());
    Ok(())
}

#[test]
fn imported_talk_reuses_owned_bounded_state_operations() -> Result<(), String> {
    let mut document: Value = serde_json::from_str(include_str!("fixtures/talk.json"))
        .map_err(|error| error.to_string())?;
    let operation = serde_json::json!({
        "track":"oteryn:quest-progress/authored-kills/count",
        "from":{"kind":"between","minimum":0,"maximum":2},
        "effect":{"kind":"add","value":1}
    });
    document["quests"][0]["stages"][0]["trigger"]["callback"]["state_ops"] =
        serde_json::json!([operation]);
    let bindings = Bindings::parse(document.to_string().as_bytes())?;
    let base =
        crate::quest::QuestStateCatalogue::empty("talk-state-ops").ok_or("content revision")?;
    let catalogue = bindings.attach(&base)?;
    let callback = bindings.reward_callbacks().next().ok_or("callback")?;
    let transition = catalogue.transition(&callback.key).ok_or("transition")?;
    let tracks = std::collections::BTreeMap::from([
        ("oteryn:quest-progress/authored-kills/phase".into(), 0),
        ("oteryn:quest-progress/authored-kills/count".into(), 2),
    ]);
    let changes = catalogue
        .evaluate(transition, &tracks, 0)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        changes
            .iter()
            .find(|change| change.track.ends_with("/count"))
            .ok_or("counter")?
            .after,
        3
    );
    let mut foreign = document.clone();
    foreign["quests"][0]["stages"][0]["trigger"]["callback"]["state_ops"][0]["track"] =
        "oteryn:quest-progress/foreign".into();
    assert!(Bindings::parse(foreign.to_string().as_bytes()).is_err());
    let mut overflow = document;
    overflow["quests"][0]["stages"][0]["trigger"]["callback"]["state_ops"][0]["from"]["maximum"] =
        3.into();
    assert!(Bindings::parse(overflow.to_string().as_bytes()).is_err());
    Ok(())
}

#[test]
fn native_partial_claim_hold_allows_only_admission_free_nonreward_progress() -> Result<(), String> {
    for document in [
        super::super::terrain_use_tests::document(),
        serde_json::from_slice(include_bytes!("fixtures/door_use.json"))
            .map_err(|error| error.to_string())?,
    ] {
        let mut bindings =
            Bindings::parse(&serde_json::to_vec(&document).map_err(|e| e.to_string())?)?;
        let index = serde_json::json!({"schema":"OTERYN_FAMILY_INDEX/v1","family":"Quest","shards":["fixture-shard"],"record_count":1});
        let recipe = serde_json::json!({"requirements":{"min_level":0,"premium":false,"prerequisites":[]},"stages":[{"key":"s1","kind":"use","count":1}]});
        let identity = serde_json::json!({"key":bindings.quests[0].quest,"revision":"authored-r1"});
        let mut shard = serde_json::json!({"schema":"OTERYN_QUEST_TREE_SHARD/v1","family":"Quest","records":[{"definition":{
            "identity":identity,"missing_data":[{"code":"claim_native_lowering_missing"}],
            "oteryn_recipe":{"profile":"chosen_source_completion_v1","chosen_data_complete":true,"payload":{"identity":identity,"recipe":recipe}}
        }}]});
        let repin = |bindings: &mut Bindings, shard: &Value| -> Result<(), String> {
            bindings.quests[0].recipe_sha256 = Sha256::digest(
                serde_json::to_vec(
                    &shard["records"][0]["definition"]["oteryn_recipe"]["payload"]["recipe"],
                )
                .map_err(|e| e.to_string())?,
            )
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
            Ok(())
        };
        repin(&mut bindings, &shard)?;
        evidence(&index, &shard)?.verify(&bindings)?;
        let mut completion = bindings.clone();
        completion.quests[0].stages[0].completes = true;
        assert!(evidence(&index, &shard)?.verify(&completion).is_err());
        for (field, value) in [
            ("min_level", serde_json::json!(50)),
            ("premium", serde_json::json!(true)),
            ("prerequisites", serde_json::json!(["Other quest"])),
        ] {
            let mut denied = shard.clone();
            denied["records"][0]["definition"]["oteryn_recipe"]["payload"]["recipe"]["requirements"]
                [field] = value;
            let mut bound = bindings.clone();
            repin(&mut bound, &denied)?;
            assert!(
                evidence(&index, &denied)?.verify(&bound).is_err(),
                "actor admission bypass: {field}"
            );
        }
        shard["records"][0]["definition"]["missing_data"] = serde_json::json!([{"code":"claim_native_lowering_missing"},{"code":"claim_item_semantics_missing"}]);
        assert!(evidence(&index, &shard)?.verify(&bindings).is_err());
    }
    Ok(())
}

#[test]
fn typed_premium_admission_must_match_the_canonical_recipe() -> Result<(), String> {
    let mut document = super::super::terrain_use_tests::document();
    document["quests"][0]["admission"] = serde_json::json!({"minimum_level":0,"premium":true});
    let mut bindings = Bindings::parse(&serde_json::to_vec(&document).map_err(|e| e.to_string())?)?;
    let recipe = serde_json::json!({"requirements":{"min_level":0,"premium":true,"prerequisites":[]},"stages":[{"key":"s1","kind":"use","count":1}]});
    bindings.quests[0].recipe_sha256 =
        Sha256::digest(serde_json::to_vec(&recipe).map_err(|e| e.to_string())?)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
    let identity = serde_json::json!({"key":bindings.quests[0].quest,"revision":"authored-r1"});
    let index = serde_json::json!({"schema":"OTERYN_FAMILY_INDEX/v1","family":"Quest","shards":["fixture-shard"],"record_count":1});
    let shard = serde_json::json!({"schema":"OTERYN_QUEST_TREE_SHARD/v1","family":"Quest","records":[{"definition":{
        "identity":identity,"missing_data":[{"code":"claim_native_lowering_missing"}],
        "oteryn_recipe":{"profile":"chosen_source_completion_v1","chosen_data_complete":true,"payload":{"identity":identity,"recipe":recipe}}
    }}]});
    evidence(&index, &shard)?.verify(&bindings)?;
    bindings.quests[0].admission = None;
    assert!(
        evidence(&index, &shard)?.verify(&bindings).is_err(),
        "premium may not be implicit"
    );
    document["quests"][0]["admission"]["premium"] = false.into();
    let mut wrong = Bindings::parse(&serde_json::to_vec(&document).map_err(|e| e.to_string())?)?;
    wrong.quests[0].recipe_sha256 = bindings.quests[0].recipe_sha256.clone();
    assert!(evidence(&index, &shard)?.verify(&wrong).is_err());
    Ok(())
}

#[test]
fn typed_prerequisite_admission_must_match_the_chosen_requirement_names() -> Result<(), String> {
    let mut document = super::super::terrain_use_tests::document();
    document["quests"][0]["admission"] = serde_json::json!({"minimum_level":0,"prerequisites":[{"requirement":"Other quest","quest":"oteryn:quest.m01c_dependency"}]});
    let mut bindings = Bindings::parse(&serde_json::to_vec(&document).map_err(|e| e.to_string())?)?;
    let recipe = serde_json::json!({"requirements":{"min_level":0,"premium":false,"prerequisites":["Other quest"]},"stages":[{"key":"s1","kind":"use","count":1}]});
    bindings.quests[0].recipe_sha256 =
        Sha256::digest(serde_json::to_vec(&recipe).map_err(|e| e.to_string())?)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
    let identity = serde_json::json!({"key":bindings.quests[0].quest,"revision":"authored-r1"});
    let index = serde_json::json!({"schema":"OTERYN_FAMILY_INDEX/v1","family":"Quest","shards":["fixture-shard"],"record_count":1});
    let shard = serde_json::json!({"schema":"OTERYN_QUEST_TREE_SHARD/v1","family":"Quest","records":[{"definition":{
        "identity":identity,"missing_data":[{"code":"claim_native_lowering_missing"}],
        "oteryn_recipe":{"profile":"chosen_source_completion_v1","chosen_data_complete":true,"payload":{"identity":identity,"recipe":recipe}}
    }}]});
    evidence(&index, &shard)?.verify(&bindings)?;
    bindings.quests[0].admission = None;
    assert!(evidence(&index, &shard)?.verify(&bindings).is_err());
    document["quests"][0]["admission"]["prerequisites"][0]["requirement"] =
        "Different quest".into();
    let mut wrong = Bindings::parse(&serde_json::to_vec(&document).map_err(|e| e.to_string())?)?;
    wrong.quests[0].recipe_sha256 = bindings.quests[0].recipe_sha256.clone();
    assert!(evidence(&index, &shard)?.verify(&wrong).is_err());
    Ok(())
}

#[test]
fn chosen_level_resolves_only_the_original_unknown_level() -> Result<(), String> {
    let mut doc: Value = serde_json::from_slice(include_bytes!("fixtures/task_board_use.json"))
        .map_err(|e| e.to_string())?;
    doc["quests"][0]["admission"] = serde_json::json!({"minimum_level":100});
    let mut bindings = Bindings::parse(doc.to_string().as_bytes())?;
    let recipe = serde_json::json!({"requirements":{"basis":"CHOSEN_OTERYN_APPROXIMATION","min_level":100,"premium":false,"prerequisites":[]},"stages":[{"key":"s1","kind":"use","count":1}]});
    bindings.quests[0].recipe_sha256 =
        Sha256::digest(serde_json::to_vec(&recipe).map_err(|e| e.to_string())?)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
    let index = serde_json::json!({"schema":"OTERYN_FAMILY_INDEX/v1","family":"Quest","shards":["fixture-shard"],"record_count":1});
    let shard = serde_json::json!({"schema":"OTERYN_QUEST_TREE_SHARD/v1","family":"Quest","records":[{"definition":{
        "identity":{"key":bindings.quests[0].quest},
        "missing_data":[{"code":"requirement_unknown","field":"min_level"},{"code":"quest_native_lowering_missing"}],
        "oteryn_recipe":{"profile":"chosen_source_completion_v1","chosen_data_complete":true,
            "payload":{"identity":{"key":bindings.quests[0].quest},"recipe":recipe}}
    }}]});
    evidence(&index, &shard)?.verify(&bindings)?;
    for field in ["premium", "vocation", "unresolved_items"] {
        let mut held = shard.clone();
        held["records"][0]["definition"]["missing_data"][0]["field"] = field.into();
        assert!(
            evidence(&index, &held)?.verify(&bindings).is_err(),
            "unresolved {field} remains blocked"
        );
    }
    let mut held = shard;
    let definition = &mut held["records"][0]["definition"];
    definition["definition_profile"] = "oteryn_authored_v1".into();
    definition["data_complete"] = true.into();
    definition["recipe"] = recipe;
    assert!(
        evidence(&index, &held)?.verify(&bindings).is_err(),
        "native authored gaps are never donor gaps"
    );
    Ok(())
}

#[test]
fn qm55_save_scope_requires_daily_canonical_recipe_even_with_a_matching_digest()
-> Result<(), String> {
    let (bindings, index, shard) = canonical_inputs()?;
    let original = serde_json::to_value(bindings).map_err(|e| e.to_string())?;
    for repeat in ["once", "daily"] {
        let mut source = shard.clone();
        source["records"][0]["definition"]["recipe"]["repeat"] = serde_json::json!({"kind":repeat});
        let mut value = original.clone();
        let quest = &mut value["quests"][0];
        quest["recipe_sha256"] = Sha256::digest(
            serde_json::to_vec(&source["records"][0]["definition"]["recipe"])
                .map_err(|e| e.to_string())?,
        )
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .into();
        let mut restart = quest["stages"][0]["trigger"]["callback"].clone();
        restart["key"] = crate::quest::shared_world_progress::save_event_restart_key(
            quest["quest"].as_str().ok_or("quest")?,
        )
        .into();
        restart["storage"]=serde_json::Value::Array(quest["tracks"].as_array().ok_or("tracks")?.iter().map(|t|serde_json::json!({"track":t["key"],"minimum":t["minimum"],"maximum":t["maximum"],"set":t["initial"]})).collect());
        quest["occurrence"] =
            serde_json::json!({"kind":"server_save","world_change":"grimvale","restart":restart});
        let bindings = Bindings::parse(&serde_json::to_vec(&value).map_err(|e| e.to_string())?)?;
        assert_eq!(
            evidence(&index, &source)?.verify(&bindings).is_ok(),
            repeat == "daily"
        );
    }
    Ok(())
}

// Preserve main's original recipe, population and catalogue-extension witnesses.
mod main_native_contract {
    use super::*;

    fn binding() -> Result<Bindings, String> {
        Bindings::parse(include_bytes!("fixtures/kill.json"))
    }

    fn canonical_inputs() -> Result<(Bindings, Value, Value), String> {
        let mut bindings = binding()?;
        let recipe = serde_json::json!({"stages":[{"key":"native","count":1}],"summary":"Canonical chosen fixture"});
        bindings.quests[0].recipe_sha256 =
            Sha256::digest(serde_json::to_vec(&recipe).map_err(|error| error.to_string())?)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
        let index = serde_json::json!({"schema":"OTERYN_FAMILY_INDEX/v1","family":"Quest","shards":["fixture-shard"],"record_count":1});
        let shard = serde_json::json!({"schema":"OTERYN_QUEST_TREE_SHARD/v1","family":"Quest","records":[{"definition":{
            "identity":{"key":bindings.quests[0].quest,"revision":"authored-r1"},"definition_profile":"oteryn_authored_v1",
            "data_complete":true,"missing_data":[{"code":"quest_native_lowering_missing"},{"code":"authored_trigger_and_delivery_bindings_missing"}],"recipe":recipe
        }}]});
        Ok((bindings, index, shard))
    }

    fn evidence(index: &Value, shard: &Value) -> Result<RecipeEvidence, String> {
        RecipeEvidence::from_documents(&index.to_string(), &[("fixture-shard", &shard.to_string())])
    }

    #[test]
    fn canonical_admission_rejects_stale_recipes_and_unresolved_data_holds() -> Result<(), String> {
        let (bindings, index, shard) = canonical_inputs()?;
        evidence(&index, &shard)?.verify(&bindings)?;
        let mut stale = bindings.clone();
        stale.quests[0].recipe_sha256 = "f".repeat(64);
        assert!(
            evidence(&index, &shard)?
                .verify(&stale)
                .is_err_and(|error| error.contains("recipe digest differs"))
        );
        let mut held = shard.clone();
        held["records"][0]["definition"]["missing_data"][0]["code"] = "requirement_unknown".into();
        assert!(
            evidence(&index, &held)?
                .verify(&bindings)
                .is_err_and(|error| error.contains("unresolved data holds"))
        );
        held = shard;
        held["records"][0]["definition"]["data_complete"] = false.into();
        assert!(
            evidence(&index, &held)?
                .verify(&bindings)
                .is_err_and(|error| error.contains("complete chosen recipe"))
        );
        Ok(())
    }

    #[test]
    fn canonical_shard_membership_and_population_are_exact() -> Result<(), String> {
        let (_, index, shard) = canonical_inputs()?;
        let mut wrong = index.clone();
        wrong["shards"][0] = "missing-shard".into();
        assert!(evidence(&wrong, &shard).is_err());
        wrong = index.clone();
        wrong["shards"]
            .as_array_mut()
            .ok_or("shards")?
            .push("fixture-shard".into());
        assert!(evidence(&wrong, &shard).is_err());
        wrong = index;
        wrong["record_count"] = 2.into();
        assert!(evidence(&wrong, &shard).is_err());
        let mut duplicated = shard;
        let row = duplicated["records"][0].clone();
        duplicated["records"]
            .as_array_mut()
            .ok_or("records")?
            .push(row);
        assert!(evidence(&wrong, &duplicated).is_err_and(|error| error.contains("duplicate")));
        Ok(())
    }

    #[test]
    fn binding_document_union_refuses_duplicate_owners_and_unknown_fields() -> Result<(), String> {
        let bindings = binding()?;
        let source = serde_json::to_string(&bindings).map_err(|error| error.to_string())?;
        assert_eq!(Bindings::parse_documents(&[&source])?, bindings);
        assert!(Bindings::parse_documents(&[&source, &source]).is_err());
        let mut unknown: Value =
            serde_json::from_str(&source).map_err(|error| error.to_string())?;
        unknown["runtime_qualified"] = true.into();
        assert!(Bindings::parse_documents(&[&unknown.to_string()]).is_err());
        Ok(())
    }

    #[test]
    fn compiled_evidence_matches_the_pinned_draccoon_recipe() -> Result<(), String> {
        let evidence = RecipeEvidence::embedded()?;
        let mut bindings = binding()?;
        let recipe = evidence
            .recipes
            .get(&bindings.quests[0].quest)
            .ok_or("canonical chosen recipe")?;
        assert_eq!(
            recipe.digest.as_deref(),
            Some("c6bb54b0c423a165891b0ca32fb305a0963d1a06417249b0b317ec34cf65e708")
        );
        bindings.quests[0].recipe_sha256 = recipe.digest.clone().ok_or("digest")?;
        evidence.verify(&bindings)?;
        Ok(())
    }

    #[test]
    fn knightwatch_join_and_rank_four_require_dreamer_puzzle() -> Result<(), String> {
        use crate::quest::reward_callbacks::{TrackRequirement, offered_for};
        use std::collections::BTreeMap;

        #[derive(serde::Deserialize)]
        struct Offers {
            offers: Vec<Offer>,
        }
        #[derive(serde::Deserialize)]
        struct Offer {
            npc: String,
            next_topic: u16,
            #[serde(default)]
            requires: Vec<TrackRequirement>,
        }

        let loaded = crate::quest::loader::load_embedded_quest_state("knightwatch-prerequisite")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = offered_for(catalogue)?;
        let offers: Offers = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/quests/shared-reward-offers.json"
        )))
        .map_err(|error| error.to_string())?;
        let puzzle = "oteryn:quest-progress/chosen-source/dreamer_s_challenge_quest/s4";
        // PARTIAL: the terminal Dreamer puzzle is an independent writer.
        let without_puzzle = BTreeMap::new();
        for npc in ["oteryn:npc.the_bone_master", "oteryn:npc.the_dream_master"] {
            for topic in [2, 5] {
                let callback = callbacks
                    .iter()
                    .find(|callback| callback.npc == npc && callback.topic == topic)
                    .ok_or("Knightwatch confirmation")?;
                let offer = offers
                    .offers
                    .iter()
                    .find(|offer| offer.npc == npc && offer.next_topic == topic)
                    .ok_or("Knightwatch offer")?;
                for requirements in [&callback.requires, &offer.requires] {
                    let required = requirements
                        .iter()
                        .find(|requirement| requirement.track == puzzle)
                        .ok_or("donor Dreamer prerequisite")?;
                    assert!(
                        !required.holds(catalogue, &without_puzzle),
                        "{npc} topic {topic}"
                    );
                }
            }
        }
        Ok(())
    }

    /// The lowered tracks that no entry document names, one key per line. A capture of the
    /// loader, so a hand-listed track is added there as one sorted line. With
    /// `OTERYN_QUEST_CAPTURE` set to a directory the file is written there instead.
    fn listed_tracks(
        lowered: &std::collections::BTreeSet<String>,
        entries: &std::collections::BTreeSet<String>,
    ) -> Result<std::collections::BTreeSet<String>, String> {
        const NAME: &str = "embedded_tracks.txt";
        if let Some(directory) = std::env::var_os("OTERYN_QUEST_CAPTURE") {
            let listed: std::collections::BTreeSet<_> =
                lowered.difference(entries).cloned().collect();
            let text: String = listed.iter().map(|key| format!("{key}\n")).collect();
            std::fs::write(std::path::Path::new(&directory).join(NAME), text)
                .map_err(|error| error.to_string())?;
            return Ok(listed);
        }
        let path = format!("{}/tests/fixtures/{NAME}", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(&path).map_err(|error| format!("{path}: {error}"))?;
        Ok(text.lines().map(str::to_owned).collect())
    }

    #[test]
    fn explicit_empty_native_bindings_preserve_the_legacy_catalogue() -> Result<(), String> {
        use crate::quest::{QuestTrack, arena_completion, completion_sets, native_kills};

        // Derive the native track inventory from its source documents, rather
        // than treating omission of all common admission owners as a baseline.
        #[derive(serde::Deserialize)]
        struct Objective {
            quest: String,
            gate: String,
            track: String,
            maximum: i64,
        }
        #[derive(serde::Deserialize)]
        struct Objectives {
            objectives: Vec<Objective>,
        }
        #[derive(serde::Deserialize)]
        struct Arena {
            quest: String,
            stages: Vec<arena_completion::Stage>,
        }
        let claims: std::collections::BTreeMap<String, completion_sets::CompletionSet> =
            serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/quests/claim-sets.json"
            )))
            .map_err(|error| error.to_string())?;
        let objectives: Objectives = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/quests/native-death-objectives.json"
        )))
        .map_err(|error| error.to_string())?;
        let arena: Arena = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/quests/arena-completion.json"
        )))
        .map_err(|error| error.to_string())?;
        let mut additions = std::collections::BTreeMap::new();
        let mut track = |key: &str, quest: &str, max: i64| -> Result<(), String> {
            let value = QuestTrack {
                key: key.into(),
                quest: quest.into(),
                initial: 0,
                min: 0,
                max,
            };
            if additions.insert(key.to_owned(), value).is_some() {
                return Err(format!("duplicate expected native track: {key}"));
            }
            Ok(())
        };
        for (stage, max) in [(4, 2), (6, 1)] {
            track(
                &format!("oteryn:quest-progress/chosen-source/the_first_dragon_quest/s{stage}"),
                "oteryn:quest.the_first_dragon_quest",
                max,
            )?;
        }
        for objective in objectives.objectives {
            track(&objective.gate, &objective.quest, 1)?;
            track(&objective.track, &objective.quest, objective.maximum)?;
        }
        for (quest, rule) in &claims {
            for marker in rule.groups.iter().flatten() {
                track(&format!("oteryn:quest-progress/{marker}/claimed"), quest, 1)?;
            }
        }
        // Participation-based hunts own both tracks even before the chest is claimed.
        for row in crate::r4_entries::rows("kill-counters", "rows")? {
            if row["unlock_claim"].is_string() {
                let objective: Objective =
                    serde_json::from_value(row).map_err(|error| error.to_string())?;
                track(&objective.gate, &objective.quest, 1)?;
                track(&objective.track, &objective.quest, objective.maximum)?;
            }
        }
        let mut entry_claims = 0;
        for (name, text) in crate::r4_entries::documents("claim-sets")? {
            let claims: std::collections::BTreeMap<String, completion_sets::CompletionSet> =
                serde_json::from_str(&text).map_err(|error| format!("{name}: {error}"))?;
            for (quest, rule) in &claims {
                for marker in rule.groups.iter().flatten() {
                    track(&format!("oteryn:quest-progress/{marker}/claimed"), quest, 1)?;
                    entry_claims += 1;
                }
            }
        }
        for stage in arena.stages {
            track(&stage.track, &arena.quest, stage.goal)?;
        }
        // q115 train 2 lowers the Annual Autumn Vintage journal, so the loader's
        // vintage extension (autumn_vintage.rs) admits its production track.
        track(
            crate::quest::autumn_vintage::PROGRESS,
            crate::quest::autumn_vintage::QUEST,
            5,
        )?;
        // The claims include three Devil Helmet markers and one Dragon Corpse marker;
        // the q115 train 2 Panpipe claim set adds its `kv/panpipe` marker and the
        // vintage its production track.
        // The four cave journeys add five native chest claim tracks, and the
        // Minotaur Leather journey its `kv/minotaurleatherquest` claim marker.
        // Nightmare Teddy adds a phase gate and a participation counter.
        assert_eq!(additions.len(), 85 + 5 + 1 + 2 + entry_claims);

        let baseline = crate::quest::loader::lower_embedded_quest_state("native-admission-fixture")
            .map_err(|error| format!("{error:?}"))?;
        let empty = Bindings::parse_documents(&[])?;
        let explicit = crate::quest::loader::load_embedded_quest_state_with_bindings(
            "native-admission-fixture",
            &empty,
        )
        .map_err(|error| format!("{error:?}"))?;
        assert_eq!(baseline.counts(), explicit.counts());
        let before = baseline.catalogue();
        let after = explicit.catalogue();
        let quarry_stage = "oteryn:quest-progress/quarry-survey/stage";
        assert_eq!(
            before.tracks.get(quarry_stage),
            Some(&QuestTrack {
                key: quarry_stage.into(),
                quest: "oteryn:quest.authored.quarry_survey".into(),
                initial: 0,
                min: 0,
                max: 3,
            })
        );
        let windward_stage = "oteryn:quest-progress/windward-survey/stage";
        assert_eq!(
            before.tracks.get(windward_stage),
            Some(&QuestTrack {
                key: windward_stage.into(),
                quest: "oteryn:quest.authored.windward_survey".into(),
                initial: 0,
                min: 0,
                max: 3,
            })
        );
        // The exact lowered inventory: the hand-listed keys and those the entries register.
        let lowered: std::collections::BTreeSet<_> = before.tracks.keys().cloned().collect();
        let mut expected = std::collections::BTreeSet::new();
        for directory in [
            "native-death-bindings",
            "native-reward-callbacks",
            "npc-callbacks",
            "world-callbacks",
        ] {
            for (name, text) in crate::r4_entries::documents(directory)? {
                let document =
                    serde_json::from_str(&text).map_err(|error| format!("{name}: {error}"))?;
                expected.extend(crate::r4_entries::document_tracks(&document));
            }
        }
        expected.extend(listed_tracks(&lowered, &expected)?);
        let unlisted: Vec<_> = lowered.difference(&expected).collect();
        let absent: Vec<_> = expected.difference(&lowered).collect();
        assert!(
            unlisted.is_empty() && absent.is_empty(),
            "unlisted tracks {unlisted:?}, absent tracks {absent:?}"
        );
        let dreamer_report = "oteryn:quest-progress/chosen-source/dreamer_s_challenge_quest/s7";
        assert_eq!(
            before.tracks.get(dreamer_report),
            Some(&QuestTrack {
                key: dreamer_report.into(),
                quest: "oteryn:quest.dreamer_s_challenge_quest".into(),
                initial: 0,
                min: 0,
                max: 1,
            })
        );
        for (name, max) in [("rank", 6), ("door", 1)] {
            let key = format!("oteryn:quest-progress/quest/u8_2/vampire_hunter_quest/{name}");
            assert_eq!(
                before.tracks.get(&key),
                Some(&QuestTrack {
                    key: key.clone(),
                    quest: "oteryn:quest.vampire_hunter_quest".into(),
                    initial: 0,
                    min: 0,
                    max,
                })
            );
        }
        let festive_guard = "oteryn:quest-progress/chosen-source/the_first_dragon_quest/s5";
        assert_eq!(
            before.tracks.get(festive_guard),
            Some(&QuestTrack {
                key: festive_guard.into(),
                quest: "oteryn:quest.the_first_dragon_quest".into(),
                initial: 0,
                min: 0,
                max: 1,
            })
        );
        for pharaoh in ["omruc", "vashresamun"] {
            let key = format!(
                "oteryn:quest-progress/quest/u7_4/the_ancient_tombs/{pharaoh}_sarcophagus_claim"
            );
            let track = before.tracks.get(&key).ok_or("sarcophagus claim track")?;
            assert_eq!(track.quest, "oteryn:quest.the_ancient_tombs_quest");
        }
        for supply in ["anatomy-book", "colourful-mushroom"] {
            let key = format!("oteryn:quest-progress/dream-courts/supplies/{supply}");
            let expected = crate::quest::QuestTrack {
                key: key.clone(),
                quest: "oteryn:quest.the_dream_courts_quest.labyrinth_supplies".into(),
                initial: -1,
                min: -1,
                max: 1,
            };
            assert_eq!(before.tracks.get(&key), Some(&expected));
        }
        for (key, value) in &before.tracks {
            assert_eq!(after.tracks.get(key), Some(value), "legacy track {key}");
        }
        let admitted_additions: std::collections::BTreeMap<_, _> = after
            .tracks
            .iter()
            .filter(|(key, _)| !before.tracks.contains_key(*key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        assert_eq!(admitted_additions, additions);
        for (key, value) in &before.transitions {
            assert_eq!(
                after.transitions.get(key),
                Some(value),
                "legacy transition {key}"
            );
        }
        // Empty imported bindings must preserve the complete native admission
        // result, including rule-bound hashes, rather than the raw lowerer's hashes.
        let mut expected = arena_completion::extend(completion_sets::extend(
            native_kills::extend(before.clone())?,
        )?)?;
        crate::quest::world_callbacks::retain_tinder_box_predecessor(&mut expected)?;
        let mut expected = crate::quest::autumn_vintage::extend(expected)?;
        // Same order as the loader, so the predecessor lists compare element by element.
        crate::quest::published_quest_pins::retain_hunt_and_wrath_predecessors(&mut expected);
        crate::quest::reward_callbacks::retain_shadows_predecessor(&mut expected)?;
        crate::quest::loader::retain_quest_binding_predecessors(&mut expected)?;
        crate::quest::npc_rules::retain_kilmaresh_predecessor(&mut expected)?;
        crate::quest::reward_callbacks::retain_dream_warden_predecessors(&mut expected)?;
        crate::quest::published_quest_pins::retain_predecessors(&mut expected);
        crate::quest::published_quest_pins::retain_daily_predecessors(&mut expected);
        crate::quest::targuna_arrival::retain_predecessor(&mut expected);
        assert_eq!(expected.tracks, after.tracks);
        assert_eq!(expected.transitions, after.transitions);
        assert_eq!(expected.hashes, after.hashes);
        assert_eq!(expected.completion_sets, after.completion_sets);
        let owned: std::collections::BTreeSet<_> = additions
            .values()
            .map(|track| track.quest.clone())
            .chain(native_kills::registered_counters()?.map(|counter| counter.quest.to_owned()))
            .collect();
        for (quest, hash) in &before.hashes {
            if !owned.contains(quest) {
                assert_eq!(
                    after.hashes.get(quest),
                    Some(hash),
                    "unextended owner {quest}"
                );
            }
        }
        assert_eq!(before.npc_legacy, after.npc_legacy);
        assert_eq!(expected.predecessors, after.predecessors);
        for (quest, predecessors) in &before.predecessors {
            let admitted = after.predecessors.get(quest).ok_or(quest)?;
            assert!(
                predecessors.iter().all(|prior| admitted.contains(prior)),
                "{quest}"
            );
        }
        assert_eq!(before.authored_bindings, after.authored_bindings);
        assert!(after.native_recipe_evidence.is_some());
        Ok(())
    }

    #[test]
    fn native_recipe_evidence_survives_catalogue_extension() -> Result<(), String> {
        let mut catalogue = crate::quest::QuestStateCatalogue::empty("native-admission-fixture")
            .ok_or("revision")?;
        catalogue.native_recipe_evidence = Some(std::sync::Arc::new(RecipeEvidence::embedded()?));
        let extended = catalogue
            .with_quest(
                vec![crate::quest::QuestTrack {
                    key: "oteryn:quest-progress/native-admission-extension/phase".into(),
                    quest: "oteryn:quest.authored.native_admission_extension".into(),
                    initial: 0,
                    min: 0,
                    max: 1,
                }],
                vec![],
            )
            .map_err(|error| format!("{error:?}"))?;
        let rejected = binding()?.attach(&extended);
        assert!(rejected.is_err_and(|error| error.contains("recipe digest differs")));
        Ok(())
    }
}

#[test]
fn binding_file_errors_name_every_file_at_fault() -> Result<(), String> {
    let text = |bindings: &Bindings| serde_json::to_string(bindings).map_err(|e| e.to_string());
    let source = text(&binding()?)?;
    let load = |documents: &[(&str, &str)]| {
        combine_files(documents)
            .err()
            .ok_or("a broken binding file was accepted")
    };
    assert_eq!(combine_files(&[("a.json", &source)])?, binding()?);

    for broken in ["{", r#"{"schema":2,"quests":[]}"#] {
        let error = load(&[("a.json", &source), ("b.json", broken)])?;
        assert!(error.starts_with("b.json: "), "{error}");
    }

    let bindings = binding()?;
    let quest = &bindings.quests[0].quest;
    let error = load(&[("a.json", &source), ("b.json", &source)])?;
    assert_eq!(error, format!("b.json: {quest} is already bound by a.json"));

    // Another Quest that reuses only the transition.
    let other = "oteryn:quest.authored.second_fixture_quest";
    let second = source.replace(quest.as_str(), other);
    let error = load(&[("a.json", &source), ("b.json", &second)])?;
    assert_eq!(
        error,
        "b.json: oteryn:quest-reward/authored-kills-start is already bound by a.json"
    );
    Ok(())
}

#[test]
fn authored_binding_document_budget_fails_closed() {
    let empty_document = r#"{"schema":1,"quests":[]}"#;
    let documents = vec![empty_document; MAX_BINDING_DOCUMENTS + 1];
    assert_eq!(
        Bindings::parse_documents(&documents),
        Err("authored binding document set exceeds limits".into())
    );
}

#[test]
fn authored_binding_quest_budget_fails_closed() -> Result<(), String> {
    let mut bindings = binding()?;
    let quest = bindings.quests.first().ok_or("expected a fixture quest")?;
    bindings.quests = vec![quest.clone(); super::super::MAX_BOUND_QUESTS + 1];
    assert_eq!(
        bindings.validate(),
        Err("authored binding bounds/schema".into())
    );
    Ok(())
}

#[test]
fn authored_binding_stage_budget_fails_closed() -> Result<(), String> {
    let mut bindings = binding()?;
    let mut quest = bindings.quests.pop().ok_or("expected a fixture quest")?;
    let stage = quest.stages.first().ok_or("expected a fixture stage")?;
    quest.stages = vec![stage.clone(); 128];
    bindings.quests = vec![quest; super::super::MAX_BOUND_STAGES / 128 + 1];
    assert_eq!(
        bindings.validate(),
        Err("authored binding bounds/schema".into())
    );
    Ok(())
}

#[test]
fn cook_journey_requires_three_timed_essences_and_either_controller() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let transition = |name: &str| {
        let family = match name {
            "accept" | "ratha-briefing" | "ratha-report" | "essence-report" | "s7" => "reward",
            _ => "callback",
        };
        catalogue
            .transition(&format!("oteryn:quest-{family}/authored-cook/{name}"))
            .ok_or_else(|| format!("missing Cook transition {name}"))
    };
    let advance = |state: &mut std::collections::BTreeMap<String, i64>,
                   name: &str,
                   now|
     -> Result<(), String> {
        let step = transition(name)?;
        assert_eq!(step.completes, name == "s7");
        for change in catalogue
            .evaluate(step, state, now)
            .map_err(|e| format!("{name}: {e:?}"))?
        {
            state.insert(change.track, change.after);
        }
        Ok(())
    };
    let mut state = std::collections::BTreeMap::new();
    for name in [
        "accept",
        "ratha-briefing",
        "find-ratha",
        "ratha-report",
        "return-to-ratha",
        "vial-from-box",
    ] {
        advance(&mut state, name, 90)?;
    }
    for now in [100, 106, 112] {
        assert!(
            catalogue
                .evaluate(transition("essence-report")?, &state, now)
                .is_err()
        );
        advance(&mut state, "lure-ratha", now)?;
        let fill = transition("fill-ratha-container")?;
        assert!(catalogue.evaluate(fill, &state, now + 6).is_err());
        advance(&mut state, "fill-ratha-container", now + 5)?;
        assert!(catalogue.evaluate(fill, &state, now + 5).is_err());
        advance(&mut state, "transfer-essence", now + 5)?;
    }
    for name in [
        "essence-report",
        "fryclops-island",
        "take-fryclops-axe",
        "fire-catapult",
    ] {
        advance(&mut state, name, 120)?;
    }
    let finish = transition("s7")?;
    assert!(catalogue.evaluate(finish, &state, 121).is_err());
    for controller in ["bulltaur-controller-left", "bulltaur-controller-right"] {
        let mut route = state.clone();
        advance(&mut route, controller, 122)?;
        advance(&mut route, "s7", 123)?;
        assert_eq!(
            route["oteryn:quest-progress/authored/20_years_a_cook_quest/story"],
            7
        );
        assert!(catalogue.evaluate(finish, &route, 124).is_err());
    }
    Ok(())
}

#[test]
fn q115_pirate_scenario_lowers_npc_capture_and_terrain_to_native_transitions() -> Result<(), String>
{
    use crate::quest::{QuestEffectKind, loader, reward_callbacks};
    let loaded =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let quest = catalogue
        .authored_bindings()
        .ok_or("authored bindings")?
        .quests
        .iter()
        .find(|quest| quest.quest == "oteryn:quest.authored.a_pirate_s_death_to_me")
        .ok_or("pirate quest")?;
    // origin/staging's ship-deck route has its own carried captures; this is the
    // lighthouse route's capture stage.
    let capture = quest
        .stages
        .iter()
        .find_map(|stage| match &stage.trigger {
            super::super::Trigger::CarriedUse { callback } if stage.key == "s2-capture" => {
                Some(callback)
            }
            _ => None,
        })
        .ok_or("carried capture")?;
    assert!(capture.capture_creature);
    assert_eq!(
        capture.creature_target.as_deref(),
        Some("oteryn:creature.spectral_scum")
    );
    let counter = capture.counter.as_ref().ok_or("capture counter")?;
    assert!(reward_callbacks::primary_transition(capture)?.effects.iter().any(|effect|
        effect.track == counter.track && effect.effect == QuestEffectKind::Add(1)));
    for stage in &quest.stages {
        let transition = stage.transition(&quest.quest)?;
        assert_eq!(catalogue.transition(&transition.key), Some(&transition));
    }
    let reward = quest
        .stages
        .iter()
        .find_map(|stage| match &stage.trigger {
            super::super::Trigger::NpcDialogue { callback, .. } if stage.completes => {
                Some(callback)
            }
            _ => None,
        })
        .ok_or("Smaralda reward")?;
    // The recipe repeats once, so the share is minted once per character.
    assert!(!reward.per_occurrence_mint);
    assert_eq!(
        reward.give.as_ref().map(|give| give.item.as_str()),
        Some("oteryn:item.tibia.i5927")
    );
    Ok(())
}

#[test]
fn thieves_guild_admission_reconciles_the_exact_book_hold() -> Result<(), String> {
    const QUEST: &str = "oteryn:quest.the_thieves_guild_quest";
    let evidence = RecipeEvidence::embedded()?;
    let recipe = evidence.recipes.get(QUEST).ok_or("Thieves Guild recipe")?;
    assert!(recipe.complete);
    assert!(
        !recipe.data_holds,
        "the exact native book resolves the SOURCE hold"
    );

    let shard: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00200-00299.json"
    )))
    .map_err(|error| error.to_string())?;
    let quest = shard["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["identity"]["key"] == QUEST)
        .ok_or("Thieves Guild definition")?;
    let hold = quest["missing_data"]
        .as_array()
        .ok_or("quest holds")?
        .iter()
        .find(|hold| hold["code"] == "claim_native_lowering_missing")
        .ok_or("guild book SOURCE hold")?;
    assert!(native_claim_item_evidence::resolves_thieves_book(
        quest, hold
    ));

    let mut foreign = quest.clone();
    foreign["source_refs"]["quest"]["revision"] = "another-revision".into();
    assert!(!native_claim_item_evidence::resolves_thieves_book(
        &foreign, hold
    ));
    let mut wrong_claim = quest.clone();
    let claim = wrong_claim["source_refs"]["claims"]
        .as_array_mut()
        .ok_or("claim refs")?
        .iter_mut()
        .find(|claim| claim["key"] == hold["source_key"])
        .ok_or("guild book claim ref")?;
    claim["revision"] = "another-revision".into();
    assert!(!native_claim_item_evidence::resolves_thieves_book(
        &wrong_claim,
        hold
    ));
    let mut wrong_hold = hold.clone();
    wrong_hold["code"] = "claim_item_semantics_missing".into();
    assert!(!native_claim_item_evidence::resolves_thieves_book(
        quest,
        &wrong_hold
    ));
    Ok(())
}
