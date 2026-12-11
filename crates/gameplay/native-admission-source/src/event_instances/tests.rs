use super::*;
use serde_json::{Value, json};

const ACTIVE: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-11/observation-active.json"
);
const EMPTY: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-11/observation-empty.json"
);
const REPLIES: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-11/observation-replies.json"
);
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn scope(value: &Value) -> Result<Scope<'_>, SourceError> {
    let read = |key: &str| value[key].as_str().ok_or(SourceError::InvalidInput);
    Ok(Scope {
        world_id: read("world_id")?,
        channel_id: read("channel_id")?,
        node_id: read("node_id")?,
        assignment_epoch: read("assignment_epoch")?
            .parse()
            .map_err(|_| SourceError::InvalidInput)?,
        generation: read("scope_ownership_generation")?
            .parse()
            .map_err(|_| SourceError::InvalidInput)?,
    })
}

fn snapshot(value: &Value) -> serde_json::Result<Snapshot> {
    serde_json::from_value(json!({
        "readiness_source_revision": value["readiness_source_revision"],
        "reset_epoch": value["reset_epoch"],
        "observed_at_ms": value["observed_at_ms"],
        "active_instances": value["active_instances"],
    }))
}

#[test]
fn gpo11_observation_uses_a_separate_closed_v1_route() -> TestResult {
    assert_eq!(
        Operation::ReportEventInstancesV1.path(),
        "/internal/v1/game-auth/native-event-instances"
    );
    for fixture in [ACTIVE, EMPTY] {
        let expected = serde_json::from_str::<Value>(fixture)?;
        let body = encode(scope(&expected)?, &snapshot(&expected)?)?;
        assert_eq!(serde_json::from_str::<Value>(&body)?, expected);
    }
    Ok(())
}

#[test]
fn gpo11_observation_refuses_invalid_scope_expired_instances_and_truncated_sets() -> TestResult {
    let value = serde_json::from_str::<Value>(ACTIVE)?;
    let scope = scope(&value)?;
    let mut snapshot = snapshot(&value)?;
    assert!(matches!(
        encode(
            Scope {
                channel_id: "not-a-channel-uuid",
                ..scope
            },
            &snapshot
        ),
        Err(SourceError::InvalidInput)
    ));
    let original_time = std::mem::replace(
        &mut snapshot.observed_at_ms,
        snapshot.active_instances[0].deadline_ms.clone(),
    );
    assert!(matches!(
        encode(scope, &snapshot),
        Err(SourceError::InvalidInput)
    ));
    snapshot.observed_at_ms = original_time;
    let template = &snapshot.active_instances[0];
    snapshot.active_instances = (0..=MAX_INSTANCES)
        .map(|ordinal| Instance {
            event_instance_id: format!("35020304-0506-7008-800a-{ordinal:012x}"),
            ..template.clone()
        })
        .collect();
    assert!(matches!(
        encode(scope, &snapshot),
        Err(SourceError::CapacityExceeded)
    ));
    snapshot
        .active_instances
        .pop()
        .ok_or("expected overflow row")?;
    encode(scope, &snapshot)?;
    Ok(())
}

#[test]
fn gpo11_observation_acknowledgements_and_refusals_are_closed() -> TestResult {
    let fixtures = serde_json::from_str::<Value>(REPLIES)?;
    for (name, expected) in [
        ("accepted", Delivery::Accepted),
        ("refreshed", Delivery::Refreshed),
        ("superseded", Delivery::Superseded),
    ] {
        assert_eq!(
            acknowledge(200, &serde_json::to_vec(&fixtures[name])?),
            Ok(expected)
        );
    }
    for (status, expected) in [
        (400, NotDelivered::Malformed),
        (401, NotDelivered::Unauthenticated),
        (409, NotDelivered::Conflict),
        (429, NotDelivered::RateLimited),
        (503, NotDelivered::Unavailable),
    ] {
        let body = fixtures[status.to_string()]
            .as_str()
            .ok_or("missing refusal")?;
        assert_eq!(acknowledge(status, body.as_bytes()), Err(expected));
    }
    assert_eq!(
        acknowledge(
            200,
            br#"{"contract_version":1,"result":"accepted","extra":false}"#
        ),
        Err(NotDelivered::InvalidResponse)
    );
    assert_eq!(
        acknowledge(200, br#"{"contract_version":2,"result":"accepted"}"#),
        Err(NotDelivered::InvalidResponse)
    );
    Ok(())
}
