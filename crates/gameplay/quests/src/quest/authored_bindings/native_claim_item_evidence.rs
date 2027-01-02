//! Native claim projections reconcile historical SOURCE holds against their
//! admitted owner. Container Item holds still authorize only nonreward progress.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

crate::quest::native_facts::objects::facts!("native-claim-item-evidence.json",
    thieves: &'static str => text,
    claim: &'static str => text,
    source_claim: &'static str => text,
    dreamer: &'static str => text,
    sword: u64 => u64,
    book: u64 => u64,
    wine: [u64; 4] => numbers,
    sword_capacity: u64 => u64,
    wine_capacity: u64 => u64,
    text_item: u64 => u64,
    fluid_item: u64 => u64,
    subtype: u64 => u64,
    book_count: u64 => u64,
    sword_keys: [&'static str; 2] => texts,
    book_keys: [&'static str; 2] => texts,
    wine_keys: [&'static str; 2] => texts,
    book_heading: &'static str => text,
);

const SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../tools/content-schema/reward-claim-authoring/container_native_source.json"
));

struct Proof {
    owner: Value,
    key: String,
    revision: String,
}

impl Proof {
    fn matches(&self, quest: &Value, hold: &Value) -> bool {
        self.owner == quest["source_refs"]["quest"]
            && hold["source_key"] == self.key
            && quest["source_refs"]["claims"]
                .as_array()
                .is_some_and(|claims| {
                    claims.iter().any(|claim| {
                        claim["family"] == "RewardClaim"
                            && claim["key"] == self.key
                            && claim["revision"] == self.revision
                    })
                })
    }
}

fn proof(definition: &Value, digest: &str, revision: &Value) -> Option<Proof> {
    let native = &definition["native_contents"];
    let source = &definition["source_variant"]["source_claim"];
    if definition["definition_profile"] != "authored_variant_v1"
        || !definition["data_holds"].as_array()?.is_empty()
        || native["schema"] != "OTERYN_NATIVE_CONTAINER_REWARD/v1"
        || native["source_sha256"] != digest
        || &native["revision"] != revision
        || definition["quest"]["family"] != "Quest"
        || definition["quest"] != source["quest"]
        || source["identity"]["key"] != definition["provenance"]["pilot_key"]
        || source["identity"]["revision"] != definition["provenance"]["pilot_revision"]
    {
        return None;
    }
    let placements = definition["placements"].as_array()?;
    let projections = native["placements"].as_array()?;
    if placements.is_empty() || placements.len() != projections.len() {
        return None;
    }
    for (placement, projection) in placements.iter().zip(projections) {
        let reward = &placement["reward"];
        let container = &reward["container"];
        let expected = reward["items"].as_array()?;
        let contents = projection["contents"].as_array()?;
        if container["family"] != "Item"
            || projection["root"] != *container
            || !reward
                .as_object()?
                .keys()
                .all(|key| matches!(key.as_str(), "items" | "container"))
            || contents.len() != expected.len()
            || !contents.iter().zip(expected).all(|(native, original)| {
                native["item"] == original["item"] && native["count"] == original["count"]
            })
            || contents.len() > 20
            || !contents.iter().all(|child| {
                child["item"]["family"] == "Item"
                    && child["count"]
                        .as_u64()
                        .is_some_and(|count| (1..=100).contains(&count))
            })
            || !placement["source_binding"]["legacy_unique_ids"]
                .as_array()?
                .iter()
                .any(|binding| {
                    binding["server"] == "crystalserver"
                        && binding["unique_id"].as_u64().is_some()
                        && binding["unique_id"] == projection["unique_id"]
                })
        {
            return None;
        }
    }
    Some(Proof {
        owner: definition["quest"].clone(),
        key: source["identity"]["key"].as_str()?.into(),
        revision: source["identity"]["revision"].as_str()?.into(),
    })
}

pub(super) fn resolves(quest: &Value, hold: &Value) -> bool {
    if hold["code"] != "claim_item_semantics_missing" {
        return false;
    }
    static PROOFS: OnceLock<Vec<Proof>> = OnceLock::new();
    let proofs = PROOFS.get_or_init(|| {
        let digest: String = Sha256::digest(SOURCE.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let Ok(source) = serde_json::from_str::<Value>(SOURCE) else {
            return Vec::new();
        };
        let mut proofs = Vec::new();
        for (_, document) in super::NATIVE_CLAIM_SHARDS {
            let Ok(shard) = serde_json::from_str::<Value>(document) else {
                return Vec::new();
            };
            let Some(records) = shard["records"].as_array() else {
                return Vec::new();
            };
            if records.len() > 4096 {
                return Vec::new();
            }
            proofs.extend(
                records
                    .iter()
                    .filter_map(|row| proof(&row["definition"], &digest, &source["revision"])),
            );
        }
        proofs
    });
    proofs.iter().any(|proof| proof.matches(quest, hold))
}

/// The archived RewardBook is a standalone native text claim. Preserve the
/// SOURCE core digest and reconcile only its exact generated native lowering.
pub(super) fn resolves_thieves_book(quest: &Value, hold: &Value) -> bool {
    const QUEST: &str = FACTS.thieves;
    const CLAIM: &str = FACTS.claim;
    const SOURCE_CLAIM: &str = FACTS.source_claim;
    const CONTENTS_SHA256: &str =
        "c8f3451cdd6cfc42836542ad5ec06c5650180ab60292b514294d3c5a873db7a0";
    if quest["identity"]["key"] != QUEST
        || hold["code"] != "claim_native_lowering_missing"
        || hold["source_key"] != SOURCE_CLAIM
    {
        return false;
    }

    static PROOF: OnceLock<Option<Proof>> = OnceLock::new();
    let proof = PROOF.get_or_init(|| {
        for (_, document) in super::NATIVE_CLAIM_SHARDS {
            let shard: Value = serde_json::from_str(document).ok()?;
            for row in shard["records"].as_array()? {
                let claim = &row["definition"];
                if claim["identity"]["key"] != CLAIM {
                    continue;
                }
                let native = &claim["native_contents"];
                let bytes = serde_json::to_vec(native).ok()?;
                let digest: String = Sha256::new()
                    .chain_update(bytes)
                    .chain_update(b"\n")
                    .finalize()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                if claim["definition_profile"] != "authored_variant_v1"
                    || !claim["data_holds"].as_array()?.is_empty()
                    || claim["provenance"]["pilot_key"] != SOURCE_CLAIM
                    || digest != CONTENTS_SHA256
                {
                    return None;
                }
                return Some(Proof {
                    owner: claim["quest"].clone(),
                    key: SOURCE_CLAIM.into(),
                    revision: claim["provenance"]["pilot_revision"].as_str()?.into(),
                });
            }
        }
        None
    });
    proof
        .as_ref()
        .is_some_and(|proof| proof.matches(quest, hold))
}

// Each row pairs the native claim and its exact donor identity with the ordered placements.
struct AuxiliaryClaim {
    keys: [&'static str; 2],
    placements: &'static [u64],
    accepts_item_hold: bool,
}

const AUXILIARY: [AuxiliaryClaim; 3] = [
    AuxiliaryClaim {
        keys: FACTS.sword_keys,
        placements: &[FACTS.sword],
        accepts_item_hold: false,
    },
    AuxiliaryClaim {
        keys: FACTS.book_keys,
        placements: &[FACTS.book],
        accepts_item_hold: false,
    },
    AuxiliaryClaim {
        keys: FACTS.wine_keys,
        placements: &FACTS.wine,
        accepts_item_hold: true,
    },
];

/// Dreamer's Challenge uses these existing reward owners for side chests.
/// The source definition keeps its historical holds for the source inventory.
pub(super) fn resolves_dreamer_auxiliary(quest: &Value, hold: &Value) -> bool {
    if quest["identity"]["key"] != FACTS.dreamer {
        return false;
    }
    let Some(claim) = AUXILIARY
        .iter()
        .find(|claim| hold["source_key"] == claim.keys[1])
    else {
        return false;
    };
    if hold["code"] != "claim_native_lowering_missing"
        && !(claim.accepts_item_hold && hold["code"] == "claim_item_semantics_missing")
    {
        return false;
    }
    static ADMITTED: OnceLock<Vec<Proof>> = OnceLock::new();
    ADMITTED
        .get_or_init(dreamer_auxiliary_proofs)
        .iter()
        .any(|proof| {
            proof.owner == quest["source_refs"]["quest"]
                && hold["source_key"] == proof.key
                && quest["source_refs"]["claims"]
                    .as_array()
                    .is_some_and(|claims| {
                        claims.iter().any(|claim| {
                            claim["key"] == proof.key && claim["revision"] == proof.revision
                        })
                    })
        })
}

fn dreamer_auxiliary_proofs() -> Vec<Proof> {
    let Ok(source) = serde_json::from_str::<Value>(SOURCE) else {
        return Vec::new();
    };
    let digest: String = Sha256::digest(SOURCE.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut proofs = Vec::new();
    for (_, document) in super::NATIVE_CLAIM_SHARDS {
        let Ok(shard) = serde_json::from_str::<Value>(document) else {
            return Vec::new();
        };
        let Some(records) = shard["records"].as_array() else {
            return Vec::new();
        };
        proofs.extend(
            records
                .iter()
                .filter_map(|row| dreamer_auxiliary_proof(&row["definition"], &source, &digest)),
        );
    }
    proofs
}

fn dreamer_auxiliary_proof(definition: &Value, source: &Value, digest: &str) -> Option<Proof> {
    let claim = AUXILIARY
        .iter()
        .find(|claim| definition["identity"]["key"] == claim.keys[0])?;
    let source_key = claim.keys[1];
    if claim.keys[0].rsplit_once('.')?.1 != source_key.rsplit_once('/')?.1 {
        return None;
    }
    let uids = claim.placements;
    let native = &definition["native_contents"];
    let source_ref = &definition["source_variant"]["source_claim"];
    let placements = definition["placements"].as_array()?;
    let projected = native["placements"].as_array()?;
    if !definition["data_holds"].as_array()?.is_empty()
        || definition["definition_profile"] != "authored_variant_v1"
        || definition["provenance"]["pilot_key"] != source_key
        || source_ref["identity"]["key"] != source_key
        || source_ref["identity"]["revision"] != definition["provenance"]["pilot_revision"]
        || definition["quest"] != source_ref["quest"]
        || native["schema"] != "OTERYN_NATIVE_CONTAINER_REWARD/v1"
        || native["source_sha256"] != digest
        || native["revision"] != source["revision"]
        || placements.len() != uids.len()
        || projected.len() != uids.len()
    {
        return None;
    }
    for ((placement, projection), &uid) in placements.iter().zip(projected).zip(uids) {
        let evidence = source[if uid == FACTS.book {
            "leaf_entries"
        } else {
            "entries"
        }]
        .as_array()?
        .iter()
        .find(|entry| entry["unique_id"] == uid)?;
        if !dreamer_placement_matches(placement, projection, evidence, source, uid) {
            return None;
        }
    }
    Some(Proof {
        owner: definition["quest"].clone(),
        key: source_key.into(),
        revision: source_ref["identity"]["revision"].as_str()?.into(),
    })
}

fn dreamer_placement_matches(
    placement: &Value,
    projection: &Value,
    evidence: &Value,
    source: &Value,
    uid: u64,
) -> bool {
    let setting = &evidence["setting"];
    let binding = &placement["source_binding"];
    let Some(rewards) = setting["reward"].as_array() else {
        return false;
    };
    let Some(contents) = projection["contents"].as_array() else {
        return false;
    };
    let item_matches = |item: &Value, number: &Value| {
        item["family"] == "Item"
            && item["revision"] == "definition-r1"
            && number
                .as_u64()
                .is_some_and(|number| item["key"] == format!("oteryn:item.tibia.i{number}"))
    };
    if projection["unique_id"] != uid
        || projection["line"] != evidence["line"]
        || projection["completion"]["kind"] != "storage"
        || projection["completion"]["key"] != setting["storage"]["expr"]
        || binding["project_position"] != setting["itemPos"]
        || placement["appearance_tibia_id"] != setting["itemId"]
        || !binding["legacy_unique_ids"].as_array().is_some_and(|ids| {
            ids.iter()
                .any(|id| id["server"] == "crystalserver" && id["unique_id"] == uid)
        })
    {
        return false;
    }
    let text = || {
        source["text_entries"]
            .as_array()?
            .iter()
            .find(|entry| entry["unique_id"] == uid)
    };
    if uid == FACTS.book {
        let [reward] = rewards.as_slice() else {
            return false;
        };
        return contents.is_empty()
            && projection["capacity"].is_null()
            && item_matches(&projection["root"], &reward[0])
            && reward[1] == FACTS.book_count
            // The chosen text prepends the heading to the unchanged donor names.
            && text().is_some_and(|entry| {
                projection["root_text"]
                    .as_str()
                    .and_then(|text| text.strip_prefix(FACTS.book_heading)?.strip_prefix('\n'))
                    == entry["text"].as_str()
                    && entry["text"].is_string()
            });
    }
    item_matches(&projection["root"], &setting["container"])
        && projection["capacity"]
            == if uid == FACTS.sword {
                FACTS.sword_capacity
            } else {
                FACTS.wine_capacity
            }
        && contents.len() == rewards.len()
        && contents.iter().zip(rewards).all(|(item, reward)| {
            item_matches(&item["item"], &reward[0])
                && item["count"] == reward[1]
                && if reward[0] == FACTS.text_item {
                    text().is_some_and(|entry| item["text"] == entry["text"])
                } else if reward[0] == FACTS.fluid_item {
                    item["fluid_subtype"] == FACTS.subtype
                } else {
                    item.get("text").is_none() && item.get("fluid_subtype").is_none()
                }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dreamer_claims_have_distinct_placements_and_exact_source_proofs() {
        let proofs = dreamer_auxiliary_proofs();
        let mut native = std::collections::BTreeSet::new();
        let mut sources = std::collections::BTreeSet::new();
        let mut placements = std::collections::BTreeSet::new();
        for claim in AUXILIARY {
            let [key, source] = claim.keys;
            assert!(native.insert(key) && sources.insert(source));
            assert_eq!(key.rsplit('.').next(), source.rsplit('/').next());
            assert!(claim.placements.iter().all(|uid| placements.insert(uid)));
            assert_eq!(proofs.iter().filter(|proof| proof.key == source).count(), 1);
        }
    }

    #[test]
    fn complete_native_container_evidence_is_exact_and_never_partial() -> Result<(), String> {
        let mut found = None;
        for (_, document) in super::super::NATIVE_CLAIM_SHARDS {
            let shard: Value = serde_json::from_str(document).map_err(|error| error.to_string())?;
            for row in shard["records"].as_array().ok_or("claim records")? {
                if row["definition"]["identity"]["key"] == "oteryn:reward-claim.kv.draconia1" {
                    found = Some(row["definition"].clone());
                }
            }
        }
        let definition = found.ok_or("Draconia native container")?;
        let digest: String = Sha256::digest(SOURCE.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let source: Value = serde_json::from_str(SOURCE).map_err(|error| error.to_string())?;
        assert!(proof(&definition, &digest, &source["revision"]).is_some());
        for mutation in 0..7 {
            let mut invalid = definition.clone();
            match mutation {
                0 => invalid["data_holds"] = serde_json::json!([{"category":"item"}]),
                1 => invalid["quest"]["key"] = "canary:quest/other".into(),
                2 => invalid["native_contents"]["source_sha256"] = "0".repeat(64).into(),
                3 => {
                    invalid["native_contents"]["placements"][0]["contents"] = serde_json::json!([])
                }
                4 => invalid["native_contents"]["placements"][0]["unique_id"] = 0.into(),
                5 => invalid["native_contents"]["placements"][0]["contents"][0]["count"] = 2.into(),
                _ => invalid["provenance"]["pilot_key"] = "canary:reward-claim/other".into(),
            }
            assert!(
                proof(&invalid, &digest, &source["revision"]).is_none(),
                "accepted mutation {mutation}"
            );
        }
        Ok(())
    }
}
