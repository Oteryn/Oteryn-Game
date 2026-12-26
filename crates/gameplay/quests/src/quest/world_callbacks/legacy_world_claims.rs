//! Source World callbacks retain their existing per-character RewardClaim identities.
//! This resolves immutable source pairs, never an alias supplied by a caller.
use super::{ActorKind, Callback, Trigger};
use crate::quest::reward_callbacks::{ItemReward, NativeClaimBinding};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::OnceLock};

const CALLBACKS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/quests/world-callbacks/m39-stories.json"
));
const CLAIMS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/interactions/reward_claims/reward-claims-00200-00230.json"
));
const SERPENTINE_BINDING: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/quests/authored-bindings/serpentine_tower_journey.json"
));
const SERPENTINE_CLAIMS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/interactions/reward_claims/reward-claims-00100-00199.json"
));
crate::quest::const_profile::profile! { "legacy-claim-keys.json";
    pub SERPENTINE_PEARL_CLAIM: &'static str = serpentine_pearl_claim: text,
    pub OUTFOX_CACHE: &'static str = outfox_cache: text,
}
const TIBIA_TALES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/quests/world-callbacks/tibia-tales.json"
));
const TIBIA_TALES_CLAIMS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/interactions/reward_claims/reward-claims-00100-00199.json"
));
const OASIS_CALLBACKS: &str =
    include_str!("../../../../../../content/quests/world-callbacks/qd-steal-from-thieves.json");
const SOURCE_OUTFITS: &str =
    include_str!("../../../../../../content/quests/world-callbacks/source-outfits.json");
const PARADOX_CALLBACKS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/quests/world-callbacks/l6-world-puzzles.json"
));
const PARADOX_CLAIMS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/interactions/reward_claims/reward-claims-00100-00199.json"
));
struct Binding {
    callback: Callback,
    claim: NativeClaimBinding,
    source_unique: u16,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimSource {
    appearances: Vec<u16>,
    quest_alias: Option<String>,
    explicit_uid: Option<u16>,
    action: Option<u16>,
    required_uid: Option<u16>,
    native_ordinal: Option<u8>,
    premium: bool,
    bindings: Vec<ClaimPair>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimPair {
    callback: String,
    claim: String,
    item: String,
    count: u16,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Sources {
    books: ClaimSource,
    serpentine: ClaimSource,
    paradox: ClaimSource,
    outfox: ClaimSource,
    oasis: ClaimSource,
    crossbow: ClaimSource,
}

const PROFILES: &str =
    include_str!("../../../../../../content/quests/native-mechanics/legacy-world-claims.json");

fn sources(text: &str) -> Result<Sources, String> {
    let sources: Sources = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut callbacks = BTreeSet::new();
    let mut claims = BTreeSet::new();
    for source in [
        &sources.books,
        &sources.serpentine,
        &sources.paradox,
        &sources.outfox,
        &sources.oasis,
        &sources.crossbow,
    ] {
        if source.bindings.is_empty()
            || source.appearances.is_empty()
            || source.appearances.iter().collect::<BTreeSet<_>>().len() != source.appearances.len()
            || source.bindings.iter().any(|pair| {
                pair.count == 0 || !callbacks.insert(&pair.callback) || !claims.insert(&pair.claim)
            })
        {
            return Err("invalid or duplicate legacy claim".into());
        }
    }
    if !matches!(sources.serpentine.bindings.as_slice(), [pair] if pair.claim == SERPENTINE_PEARL_CLAIM)
        || !matches!(sources.outfox.bindings.as_slice(), [pair] if pair.callback == OUTFOX_CACHE)
    {
        return Err("legacy claim identity".into());
    }
    Ok(sources)
}

fn only(value: &Value, fields: &[&str]) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.keys().all(|key| fields.contains(&key.as_str())))
}

#[cfg(test)]
fn bind(callbacks: &str, claims: &str) -> Result<Vec<Binding>, String> {
    bind_pairs(&super::parse(callbacks)?, claims, &sources(PROFILES)?.books)
}

fn bind_pairs(
    callbacks: &[Callback],
    claims: &str,
    group: &ClaimSource,
) -> Result<Vec<Binding>, String> {
    let claims: Value = serde_json::from_str(claims).map_err(|error| error.to_string())?;
    if claims["schema"] != "OTERYN_REWARD_CLAIM_SHARD/v1" || claims["family"] != "RewardClaim" {
        return Err("legacy World claim shard".into());
    }
    let records = claims["records"]
        .as_array()
        .ok_or("legacy World claim records")?;
    let mut bindings = Vec::new();
    let mut positions = BTreeSet::new();
    for ClaimPair {
        callback: key,
        claim: claim_key,
        item,
        count,
    } in &group.bindings
    {
        let reward: ItemReward = serde_json::from_value(json!({
            "item": item, "count": count, "contents": [], "premium": group.premium,
        }))
        .map_err(|error| error.to_string())?;
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == *key)
            .ok_or("legacy World callback missing")?;
        let matching: Vec<_> = records
            .iter()
            .map(|row| &row["definition"])
            .filter(|definition| definition["identity"]["key"] == *claim_key)
            .collect();
        let [definition] = matching.as_slice() else {
            return Err("legacy World claim must be unique".into());
        };
        let (position, appearance) = match (group.native_ordinal, &callback.selector.native) {
            (None, None) => (
                callback
                    .selector
                    .position
                    .ok_or("legacy World claim position")?,
                callback
                    .selector
                    .appearance
                    .ok_or("legacy World claim appearance")?,
            ),
            (Some(ordinal), Some(native))
                if native.ordinal == ordinal
                    && callback.selector.position.is_none()
                    && callback.selector.appearance.is_none() =>
            {
                (native.position, native.appearance)
            }
            _ => return Err(format!("legacy World claim selector mismatch: {key}")),
        };
        let placements = definition["placements"]
            .as_array()
            .ok_or("legacy World placements")?;
        let [placement] = placements.as_slice() else {
            return Err("legacy World claim must have one placement".into());
        };
        let source = &placement["source_binding"];
        let ids = source["legacy_unique_ids"]
            .as_array()
            .ok_or("legacy World source ids")?;
        let crystal: Vec<_> = ids
            .iter()
            .filter(|id| id["server"] == "crystalserver")
            .collect();
        let [crystal] = crystal.as_slice() else {
            return Err("legacy World Crystal source must be unique".into());
        };
        let uid = crystal["unique_id"]
            .as_u64()
            .filter(|uid| (1..=u64::from(u16::MAX)).contains(uid))
            .ok_or("legacy World source id")?;
        let world_quest = callback
            .quest
            .strip_prefix(crate::quest::const_profile::QUEST_PREFIX)
            .ok_or("legacy World quest identity")?;
        let source_quest = group.quest_alias.as_deref().unwrap_or(world_quest);
        if !positions.insert(position)
            || !only(
                definition,
                &[
                    "identity",
                    "claim",
                    "placements",
                    "quest",
                    "readiness",
                    "provenance",
                ],
            )
            || definition["identity"] != json!({"key": claim_key, "revision": "reward-claim-r1"})
            || definition["claim"] != json!({"per": "character", "repeat": {"kind": "once"}})
            || definition["readiness"] != "ready"
            || definition["quest"]["family"] != "Quest"
            || definition["quest"]["key"] != format!("canary:quest/{source_quest}")
            || !only(
                placement,
                &["appearance_tibia_id", "reward", "source_binding"],
            )
            || placement["appearance_tibia_id"] != appearance
            || placement["reward"]
                != json!({"items": [{"item": {
                "family": "Item", "key": item, "revision": "definition-r1"
            }, "count": count}]})
            || !only(source, &["legacy_unique_ids", "project_position"])
            || source["project_position"]
                != json!({"x": position.x, "y": position.y, "z": -i16::from(position.floor)})
            || source["legacy_unique_ids"]
                != json!([
                    {"server": "canary", "unique_id": uid},
                    {"server": "crystalserver", "unique_id": uid},
                ])
            || callback.trigger != Trigger::Use
            || callback.actor_kind != ActorKind::Player
            || !group.appearances.contains(&appearance)
            || callback.selector.unique != group.explicit_uid
            || group
                .required_uid
                .or(group.explicit_uid)
                .is_some_and(|expected| uid != u64::from(expected))
            || callback.selector.action != group.action
            || callback.effects.item_reward.as_ref() != Some(&reward)
            || callback.effects.item_reward_cycle.is_some()
            || callback.effects.item_reward_per_use
            || callback.has_fenced_regrowth_reward()
        {
            return Err(format!("legacy World claim source mismatch: {key}"));
        }
        // These are the same semantic terms hashed by Content::bind_reward_claims.
        let terms = json!({
            "identity": definition.get("identity"),
            "claim": definition.get("claim"),
            "placements": definition.get("placements"),
        });
        let authority_sha256 =
            Sha256::digest(serde_json::to_vec(&terms).map_err(|error| error.to_string())?)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
        bindings.push(Binding {
            callback: callback.clone(),
            source_unique: u16::try_from(uid).map_err(|_| "legacy World source id")?,
            claim: NativeClaimBinding {
                key: claim_key.clone(),
                revision: "reward-claim-r1".into(),
                authority_sha256,
            },
        });
    }
    Ok(bindings)
}

fn bind_all() -> Result<Vec<Binding>, String> {
    let sources = sources(PROFILES)?;
    let mut bindings = bind_pairs(&super::parse(CALLBACKS)?, CLAIMS, &sources.books)?;
    let tower = crate::quest::authored_bindings::Bindings::parse(SERPENTINE_BINDING.as_bytes())?;
    let tower_callbacks = tower.world_callbacks().cloned().collect::<Vec<_>>();
    bindings.extend(bind_pairs(
        &tower_callbacks,
        SERPENTINE_CLAIMS,
        &sources.serpentine,
    )?);
    bindings.extend(bind_pairs(
        &super::parse(PARADOX_CALLBACKS)?,
        PARADOX_CLAIMS,
        &sources.paradox,
    )?);
    bindings.extend(bind_pairs(
        &super::parse(TIBIA_TALES)?,
        TIBIA_TALES_CLAIMS,
        &sources.outfox,
    )?);
    bindings.extend(bind_pairs(
        &super::parse(OASIS_CALLBACKS)?,
        TIBIA_TALES_CLAIMS,
        &sources.oasis,
    )?);
    bindings.extend(bind_pairs(
        &super::parse(SOURCE_OUTFITS)?,
        TIBIA_TALES_CLAIMS,
        &sources.crossbow,
    )?);
    Ok(bindings)
}

/// Preserve an existing once claim only for its exact compiled source callback.
/// The World writer still owns physical admission and atomic progress plus MINT.
pub fn legacy_world_claim(
    callback: &Callback,
) -> Result<Option<&'static NativeClaimBinding>, String> {
    legacy_world_binding(callback).map(|binding| binding.map(|binding| &binding.claim))
}

/// Retained Crystal UID from the same fully checked immutable claim authority.
/// A changed callback cannot borrow this source or bypass its legacy owner.
pub fn legacy_world_source_unique(callback: &Callback) -> Result<Option<u16>, String> {
    legacy_world_binding(callback).map(|binding| binding.map(|binding| binding.source_unique))
}

fn legacy_world_binding(callback: &Callback) -> Result<Option<&'static Binding>, String> {
    static BINDINGS: OnceLock<Result<Vec<Binding>, String>> = OnceLock::new();
    let bindings = BINDINGS
        .get_or_init(bind_all)
        .as_ref()
        .map_err(Clone::clone)?;
    let bound = bindings.iter().find(|binding| {
        callback.key == binding.callback.key
            || match &binding.callback.selector.native {
                Some(expected) => callback.selector.native.as_ref().is_some_and(|native| {
                    native.position == expected.position && native.ordinal == expected.ordinal
                }),
                None => binding.callback.selector.position.is_some_and(|expected| {
                    callback.selector.position == Some(expected)
                        || callback
                            .selector
                            .native
                            .as_ref()
                            .is_some_and(|native| native.position == expected)
                }),
            }
    });
    match bound {
        Some(binding) if callback == &binding.callback => Ok(Some(binding)),
        Some(_) => Err("legacy World claim callback changed".into()),
        None => Ok(None),
    }
}

#[cfg(test)]
#[path = "legacy_world_claims_tests.rs"]
mod tests;
