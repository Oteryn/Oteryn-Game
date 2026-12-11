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
