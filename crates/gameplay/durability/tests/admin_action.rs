use std::collections::BTreeSet;

use oteryn_gameplay_durability::durability::{
    admin_action_audit::{
        ADMIN_ACTION_EVENT_TYPE_ID, ADMIN_ACTION_RETENTION_PROFILE_ID, AdminActionOutcome,
        AdminActionTargetV1, AdminActionV1, build_admin_action_envelope,
        decode_admin_action_envelope,
    },
    item_mint_audit::{AuditError, CausationV1, EventEnvelopeV1, TransactionEventRefV1},
};
use prost::Message;
use serde_json::Value;

#[test]
fn admin_action_has_a_unique_registered_id() -> Result<(), Box<dyn std::error::Error>> {
    let registry: Value = serde_json::from_str(include_str!(
        "../../../../docs/contracts/GAME_EVENT_FOUNDATION_REGISTRY.json"
    ))?;
    let events = registry["event_types"]
        .as_array()
        .ok_or("missing event types")?;
    let mut ids = BTreeSet::new();
    for event in events {
        let id = event["id"].as_u64().ok_or("missing numeric event id")?;
        assert!(
            id > 0 && ids.insert(id),
            "invalid or duplicate event id {id}"
        );
    }
    let mut admin_actions = events
        .iter()
        .filter(|event| event["name"] == "ADMIN_ACTION");
    let admin_action = admin_actions.next().ok_or("ADMIN_ACTION is unregistered")?;
    assert!(
        admin_actions.next().is_none(),
        "duplicate ADMIN_ACTION family"
    );
    assert_eq!(admin_action["id"], ADMIN_ACTION_EVENT_TYPE_ID);
    assert_eq!(
        admin_action["retention_profile_id"],
        ADMIN_ACTION_RETENTION_PROFILE_ID
    );
    assert_eq!(
        admin_action["payload_schema"],
        "docs/contracts/game-events/v1/admin_action.proto"
    );
    assert_eq!(
        admin_action["payload_message"],
        "oteryn.events.v1.AdminActionV1"
    );
    assert_eq!(admin_action["atomic_mutation_evidence"], true);
    assert_eq!(admin_action["durability_class"], "DURABLE_AUDIT");
    assert_eq!(
        admin_action["privacy_class_floor"],
        "RESTRICTED_PLAYER_LINKED"
    );
    let profiles = registry["retention_profiles"]
        .as_array()
        .ok_or("missing retention profiles")?;
    let profile = profiles
        .iter()
        .find(|profile| profile["id"] == admin_action["retention_profile_id"])
        .ok_or("ADMIN_ACTION retention profile is unregistered")?;
    assert_eq!(profile["privacy_class"], "RESTRICTED_PLAYER_LINKED");
    Ok(())
}

#[test]
fn admin_action_round_trips_through_its_envelope() -> Result<(), AuditError> {
    let (envelope, action) = build_fixture()?;
    let (decoded_envelope, decoded_action) =
        decode_admin_action_envelope(&envelope.encode_to_vec())?;
    assert_eq!(decoded_envelope, envelope);
    assert_eq!(decoded_action, action);
    assert_eq!(envelope.event_type_id, ADMIN_ACTION_EVENT_TYPE_ID);
    assert_eq!(
        envelope.retention_profile_id,
        ADMIN_ACTION_RETENTION_PROFILE_ID
    );
    assert_eq!(
        envelope.operation_id.as_ref(),
        Some(&action.admin_operation_id)
    );
    assert!(matches!(
        envelope.causation.and_then(|value| value.cause),
        Some(CausationV1::OperationId(id)) if id == action.admin_operation_id
    ));
    assert_eq!(envelope.world_id.as_deref(), Some(&fixture_id(5)[..]));
    assert_eq!(
        envelope.transaction_event,
        Some(TransactionEventRefV1 {
            transaction_id: fixture_id(2).to_vec(),
            ordinal: 2,
            count: 2,
        }),
    );
    Ok(())
}

#[test]
fn admin_action_decoder_refuses_an_unknown_family() -> Result<(), AuditError> {
    let (mut envelope, _) = build_fixture()?;
    decode_admin_action_envelope(&envelope.encode_to_vec())?;
    envelope.event_type_id = u32::MAX;
    assert_eq!(
        decode_admin_action_envelope(&envelope.encode_to_vec()),
        Err(AuditError::InvalidInput),
    );
    Ok(())
}

fn build_fixture() -> Result<(EventEnvelopeV1, AdminActionV1), AuditError> {
    let action = AdminActionV1 {
        admin_operation_id: fixture_id(3).to_vec(),
        operator_principal: "a-17".into(),
        target: Some(AdminActionTargetV1 {
            world_id: Some(fixture_id(5).to_vec()),
            node_id: None,
            character_id: Some(fixture_id(6).to_vec()),
            account_ref: Some(fixture_id(7).to_vec()),
        }),
        receipt_id: fixture_id(4).to_vec(),
        outcome: AdminActionOutcome::Succeeded as i32,
        operation: "player.stats.set".into(),
    };
    let envelope = build_admin_action_envelope(
        fixture_id(1),
        1_765_000_000_000,
        TransactionEventRefV1 {
            transaction_id: fixture_id(2).to_vec(),
            ordinal: 2,
            count: 2,
        },
        &action,
    )?;
    Ok((envelope, action))
}

fn fixture_id(suffix: u8) -> [u8; 16] {
    [1, 2, 3, 4, 5, 6, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, suffix]
}
