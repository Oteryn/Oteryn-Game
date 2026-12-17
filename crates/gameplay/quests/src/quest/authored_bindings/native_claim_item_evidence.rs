//! Native claim projections reconcile historical SOURCE holds against their
//! admitted owner. Container Item holds still authorize only nonreward progress.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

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

/// Exact native claim variants whose generated lowering discharges their
/// SOURCE claim hold: (Quest, claim, SOURCE claim, native contents SHA-256).
const NATIVE_VARIANTS: &[(&str, &str, &str, &str)] = &[
    (
        "oteryn:quest.dreamer_s_challenge_quest",
        "oteryn:reward-claim.quest.u7_9.dreamers_challenge.bplong_sword",
        "canary:reward-claim/quest/u7_9/dreamers_challenge/bplong_sword",
        "693238cc37e0c032d9c9a9c8217af8ecac634f828195a94d06e620e1b46432d7",
    ),
    (
        "oteryn:quest.dreamer_s_challenge_quest",
        "oteryn:reward-claim.quest.u7_9.dreamers_challenge.chest_book",
        "canary:reward-claim/quest/u7_9/dreamers_challenge/chest_book",
        "cbf4f5e13bae4eb37db3041c30d858c788e587b16adba9265a48e6a4f1a51bef",
    ),
    (
        "oteryn:quest.dreamer_s_challenge_quest",
        "oteryn:reward-claim.quest.u7_9.dreamers_challenge.chests_wine",
        "canary:reward-claim/quest/u7_9/dreamers_challenge/chests_wine",
        "5d25404e84f9afa65236390b157c1a8496613a0bcd7a21c34704a4d012b2b14f",
    ),
    (
        "oteryn:quest.secret_service_quest",
        "oteryn:reward-claim.quest.u8_1.secret_service.lottery_ticket",
        "canary:reward-claim/quest/u8_1/secret_service/lottery_ticket",
        "52903d98c9f2501edb25444c3270794f504807263650a762faf19f2928f4c237",
    ),
    (
        "oteryn:quest.the_hidden_city_of_beregar_quest",
        "oteryn:reward-claim.quest.u8_4.the_hidden_city_of_beregar.bpthe_undeath_stare",
        "canary:reward-claim/quest/u8_4/the_hidden_city_of_beregar/bpthe_undeath_stare",
        "7c7249244b2f08b5218f129069664b8add5d3e319d265b2640ecfa9a42f6d7dc",
    ),
];

/// A standalone native claim variant preserves its SOURCE core digest; only
/// its exact generated native lowering reconciles the claim hold.
pub(super) fn resolves_native_variant(quest: &Value, hold: &Value) -> bool {
    if hold["code"] != "claim_native_lowering_missing" {
        return false;
    }
    let Some(&(_, claim, _, _)) = NATIVE_VARIANTS.iter().find(|(owner, _, source_claim, _)| {
        quest["identity"]["key"] == *owner && hold["source_key"] == *source_claim
    }) else {
        return false;
    };
    static PROOFS: OnceLock<Vec<(String, Proof)>> = OnceLock::new();
    PROOFS
        .get_or_init(|| {
            let mut proofs = Vec::new();
            for (_, document) in super::NATIVE_CLAIM_SHARDS {
                let Ok(shard) = serde_json::from_str::<Value>(document) else {
                    return Vec::new();
                };
                for row in shard["records"].as_array().into_iter().flatten() {
                    proofs.extend(variant_proof(&row["definition"]));
                }
            }
            proofs
        })
        .iter()
        .any(|(key, proof)| key == claim && proof.matches(quest, hold))
}

fn variant_proof(claim: &Value) -> Option<(String, Proof)> {
    let key = claim["identity"]["key"].as_str()?;
    let &(_, _, source_claim, contents_sha256) = NATIVE_VARIANTS
        .iter()
        .find(|(_, variant, _, _)| *variant == key)?;
    if claim["definition_profile"] != "authored_variant_v1"
        || !claim["data_holds"].as_array()?.is_empty()
        || claim["provenance"]["pilot_key"] != source_claim
        || contents_digest(&claim["native_contents"])? != contents_sha256
    {
        return None;
    }
    let proof = Proof {
        owner: claim["quest"].clone(),
        key: source_claim.into(),
        revision: claim["provenance"]["pilot_revision"].as_str()?.into(),
    };
    Some((key.into(), proof))
}

fn contents_digest(native: &Value) -> Option<String> {
    let bytes = serde_json::to_vec(native).ok()?;
    Some(
        Sha256::new()
            .chain_update(bytes)
            .chain_update(b"\n")
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
