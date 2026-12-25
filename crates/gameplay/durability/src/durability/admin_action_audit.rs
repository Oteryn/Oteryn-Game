//! Restricted ANL-01 evidence for committed ADM-01 effects (source `ADMIN`).

use super::item_mint_audit::{
    AuditError, CausationRefV1, CausationV1, DURABLE_AUDIT, ENVELOPE_REVISION, EventEnvelopeV1,
    RESTRICTED_PLAYER_LINKED, RL07_TECHNICAL_FIELD_BYTES_MAX, TransactionEventRefV1,
    check_technical_text, check_uuid_v7,
};
use prost::Message;
use sha2::{Digest, Sha256};

pub const ADMIN_ACTION_EVENT_TYPE_ID: u32 = 13;
pub const ADMIN_ACTION_RETENTION_PROFILE_ID: &str = "ADMIN_ACTION_AUDIT_RETENTION_V1";
const SCHEMA_REVISION: u32 = 1;
// Covers the bounded identifiers, transaction context and hash in a v1 envelope.
const MAX_ENVELOPE_BYTES: usize = 1024;

// Wire contract: docs/contracts/game-events/v1/admin_action.proto.
#[derive(Clone, PartialEq, Eq, Message)]
pub struct AdminActionV1 {
    #[prost(bytes = "vec", tag = "1")]
    pub admin_operation_id: Vec<u8>,
    /// Opaque authenticated ADM-01 actor.admin_id.
    #[prost(string, tag = "2")]
    pub operator_principal: String,
    #[prost(message, optional, tag = "3")]
    pub target: Option<AdminActionTargetV1>,
    #[prost(bytes = "vec", tag = "4")]
    pub receipt_id: Vec<u8>,
    #[prost(enumeration = "AdminActionOutcome", tag = "5")]
    pub outcome: i32,
    #[prost(string, tag = "6")]
    pub operation: String,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct AdminActionTargetV1 {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub world_id: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub node_id: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub character_id: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "4")]
    pub account_ref: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum AdminActionOutcome {
    Unspecified = 0,
    Succeeded = 1,
}

/// Build one ADMIN_ACTION for an effect that is committing with its receipt.
/// Persist the encoded envelope in that same transaction and reuse its bytes on
/// replay. The effect owner supplies the frozen event ID, time and membership
/// of the complete transaction event set, including any mandatory domain events.
pub fn build_admin_action_envelope(
    event_id: [u8; 16],
    occurred_at_unix_ms: i64,
    transaction_event: TransactionEventRefV1,
    action: &AdminActionV1,
) -> Result<EventEnvelopeV1, AuditError> {
    check_context(&event_id, occurred_at_unix_ms, &transaction_event)?;
    let target = check_action(action)?;
    let payload = action.encode_to_vec();
    Ok(EventEnvelopeV1 {
        envelope_revision: ENVELOPE_REVISION,
        event_id: event_id.to_vec(),
        event_type_id: ADMIN_ACTION_EVENT_TYPE_ID,
        event_schema_revision: SCHEMA_REVISION,
        durability_class: DURABLE_AUDIT,
        privacy_class: RESTRICTED_PLAYER_LINKED,
        retention_profile_id: ADMIN_ACTION_RETENTION_PROFILE_ID.into(),
        occurred_at_unix_ms,
        world_id: target.world_id.clone(),
        node_id: target.node_id.clone(),
        operation_id: Some(action.admin_operation_id.clone()),
        transaction_event: Some(transaction_event),
        causation: Some(CausationRefV1 {
            cause: Some(CausationV1::OperationId(action.admin_operation_id.clone())),
        }),
        server_build_id: crate::durability::character_authority::SERVER_BUILD_ID.into(),
        payload_sha256: Sha256::digest(&payload).to_vec(),
        payload,
        ..EventEnvelopeV1::default()
    })
}

/// Decode only the registered ADMIN_ACTION family and verify its audit bindings.
pub fn decode_admin_action_envelope(
    wire: &[u8],
) -> Result<(EventEnvelopeV1, AdminActionV1), AuditError> {
    if wire.len() > MAX_ENVELOPE_BYTES {
        return Err(AuditError::CapacityExceeded);
    }
    let envelope = EventEnvelopeV1::decode(wire).map_err(|_| AuditError::InvalidInput)?;
    if envelope.event_type_id != ADMIN_ACTION_EVENT_TYPE_ID
        || envelope.event_schema_revision != SCHEMA_REVISION
        || envelope.envelope_revision != ENVELOPE_REVISION
        || envelope.durability_class != DURABLE_AUDIT
        || envelope.privacy_class != RESTRICTED_PLAYER_LINKED
        || envelope.retention_profile_id != ADMIN_ACTION_RETENTION_PROFILE_ID
        || envelope.payload_sha256 != Sha256::digest(&envelope.payload).as_slice()
    {
        return Err(AuditError::InvalidInput);
    }
    check_technical_text(&envelope.server_build_id)?;
    check_context(
        &envelope.event_id,
        envelope.occurred_at_unix_ms,
        envelope
            .transaction_event
            .as_ref()
            .ok_or(AuditError::InvalidInput)?,
    )?;
    let action =
        AdminActionV1::decode(envelope.payload.as_slice()).map_err(|_| AuditError::InvalidInput)?;
    let target = check_action(&action)?;
    let cause = envelope
        .causation
        .as_ref()
        .and_then(|value| value.cause.as_ref());
    if envelope.operation_id.as_ref() != Some(&action.admin_operation_id)
        || !matches!(cause, Some(CausationV1::OperationId(id)) if id == &action.admin_operation_id)
        || envelope.world_id != target.world_id
        || envelope.node_id != target.node_id
    {
        return Err(AuditError::InvalidInput);
    }
    Ok((envelope, action))
}

fn check_context(
    event_id: &[u8],
    occurred_at_unix_ms: i64,
    transaction_event: &TransactionEventRefV1,
) -> Result<(), AuditError> {
    check_uuid_v7(event_id)?;
    check_uuid_v7(&transaction_event.transaction_id)?;
    if occurred_at_unix_ms <= 0
        || !(1..=transaction_event.count).contains(&transaction_event.ordinal)
    {
        return Err(AuditError::InvalidInput);
    }
    Ok(())
}

fn check_action(action: &AdminActionV1) -> Result<&AdminActionTargetV1, AuditError> {
    check_uuid_v7(&action.admin_operation_id)?;
    let target = action.target.as_ref().ok_or(AuditError::InvalidInput)?;
    let ids = [
        target.world_id.as_deref(),
        target.node_id.as_deref(),
        target.character_id.as_deref(),
        target.account_ref.as_deref(),
        Some(action.receipt_id.as_slice()),
    ];
    if ids
        .into_iter()
        .flatten()
        .any(|id| id.len() != 16 || id.iter().all(|&byte| byte == 0))
        || !is_identifier(&action.operator_principal)
        || !is_identifier(&action.operation)
        || action.outcome != AdminActionOutcome::Succeeded as i32
    {
        return Err(AuditError::InvalidInput);
    }
    Ok(target)
}

fn is_identifier(value: &str) -> bool {
    (1..=RL07_TECHNICAL_FIELD_BYTES_MAX).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}
