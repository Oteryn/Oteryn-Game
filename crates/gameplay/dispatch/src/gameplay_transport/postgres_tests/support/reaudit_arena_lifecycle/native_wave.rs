//! Assert the authored Drome facts on the composed wave's opponents.
use super::{TestResult, debug};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};

pub(super) use oteryn_gameplay_content::content::native_gameplay::test_support::drome_wave::fixture_policies;
use oteryn_gameplay_entities::ConditionType;

const EXPECTED: [(&str, i64); 5] = [
    ("oteryn:creature.domestikion", 1100),
    ("oteryn:creature.hoodinion", 1173),
    ("oteryn:creature.mearidion", 1246),
    ("oteryn:creature.murmillion", 1613),
    ("oteryn:creature.scissorion", 1393),
];

pub(super) fn assert_wave(
    runtime: &ChannelRuntimeV1,
    targets: &[ExactActorRef],
    wave: u32,
) -> TestResult {
    for &target in targets {
        let snapshot = runtime.companion_snapshot(target).map_err(debug)?;
        let key = &snapshot.state.policy.definition_key;
        let (_, expected) = EXPECTED
            .iter()
            .find(|(native, _)| *native == key.as_str())
            .ok_or_else(|| {
                format!("Drome spawned an opponent outside the five native keys: {key}")
            })?;
        let policy = &snapshot.state.policy;
        assert!(
            policy
                .condition_immunities
                .contains(&ConditionType::Paralysis),
            "{key}"
        );
        assert!(
            !policy.flags.illusionable && !policy.summonable && !policy.convinceable,
            "{key}"
        );
        assert_eq!(
            (snapshot.health, snapshot.maximum_health),
            (*expected, *expected),
            "{key} in wave {wave}"
        );
    }
    Ok(())
}

pub(super) fn assert_outfits(
    runtime: &ChannelRuntimeV1,
    targets: &[ExactActorRef],
) -> TestResult {
    const SOURCE: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/native-gameplay/tibiadrome-source-profile.json"
    ));
    let source: serde_json::Value = serde_json::from_str(SOURCE)?;
    let pool = source["pool"].as_array().ok_or("Drome source pool")?;
    assert_eq!(pool.len(), EXPECTED.len());
    let mut outfits = std::collections::BTreeMap::new();
    for row in pool {
        let name = row["name"].as_str().ok_or("Drome name")?;
        let key = format!("oteryn:creature.{}", name.to_ascii_lowercase());
        let look = row["look_type"].as_u64().ok_or("Drome look type")?;
        let policy = runtime.companion_policy(&key).map_err(debug)?;
        assert_eq!(policy.outfit_appearance().map(u64::from), Some(look), "{key}");
        assert!(outfits.insert(key, look).is_none());
    }
    for &target in targets {
        let actor = runtime.companion_snapshot(target).map_err(debug)?;
        assert_eq!(
            Some(&u64::from(actor.state.outfit_look_type)),
            outfits.get(&actor.state.policy.definition_key),
            "the spawned opponent must carry its native outfit"
        );
    }
    Ok(())
}
