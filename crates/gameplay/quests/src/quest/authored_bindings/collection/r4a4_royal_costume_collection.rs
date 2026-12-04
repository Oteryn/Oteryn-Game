use crate::quest::{authored_bindings::Bindings, loader::load_embedded_quest_state_with_bindings};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[test]
fn r4a4_royal_costume_token_stages_load_through_the_quest_catalogue() -> Result<(), String> {
    let shard: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00100-00199.json"
    )))
    .map_err(|error| error.to_string())?;
    let quest = "oteryn:quest.royal_costume_outfits_quest";
    let definition = shard["records"]
        .as_array()
        .ok_or("quest definitions")?
        .iter()
        .map(|record| &record["definition"])
        .find(|definition| definition["identity"]["key"] == quest)
        .ok_or("Royal Costume Outfits definition")?;
    let recipe = &definition["oteryn_recipe"]["payload"]["recipe"];
    let digest: String =
        Sha256::digest(serde_json::to_vec(recipe).map_err(|error| error.to_string())?)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
    let track = "oteryn:quest-progress/royal-costume/token-collection";
    let stages = recipe["stages"].as_array().ok_or("recipe stages")?;
    let mut collection_stages = Vec::new();
    for (previous, key) in ["s2", "s3"].into_iter().enumerate() {
        let stage = stages
            .iter()
            .find(|stage| stage["key"] == key && stage["kind"] == "collect")
            .ok_or("Royal Costume token collection stage")?;
        collection_stages.push(json!({
            "key": key, "completes": false,
            "trigger": {"kind": "collect", "collection": {
                "key": format!("oteryn:quest-collection/royal-costume/{key}"),
                "items": [{
                    "item": stage["target_items"][0]["item"]["key"],
                    "count": stage["count"]
                }],
                "storage": [{"track":track, "minimum":previous, "maximum":previous, "set":previous + 1}],
                "sources": ["canonical:oteryn:quest.royal_costume_outfits_quest"]
            }}
        }));
    }
    let bindings: Bindings = serde_json::from_value(json!({
        "schema":1,
        "quests":[{
            "quest":quest, "recipe_sha256":digest,
            "sources":["canonical:oteryn:quest.royal_costume_outfits_quest"],
            "tracks":[{"key":track, "initial":0, "minimum":0, "maximum":2}],
            "stages":collection_stages
        }]
    }))
    .map_err(|error| error.to_string())?;
    let loaded = load_embedded_quest_state_with_bindings("r4a4-royal-costume", &bindings)
        .map_err(|error| format!("{error:?}"))?;
    for key in ["s2", "s3"] {
        let key = format!("oteryn:quest-collection/royal-costume/{key}");
        let transition = loaded
            .catalogue()
            .transition(&key)
            .ok_or("token transition")?;
        assert_eq!(transition.quest, quest);
        assert!(!transition.completes);
    }
    Ok(())
}
