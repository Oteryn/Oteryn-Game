//! Game-side evidence for the paid World transfer reservation.
use crate::{
    SourceError,
    character_commands::{counter, source_authority_valid, uuid_v7},
    character_services_v2::PublishCharacterCommandReceiptV2,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const WORLD_TRANSFER_COMMAND: &str = "TransferCharacterWorld";
pub const RECOVERY_PATH: &str = "/internal/v1/game-auth/world-transfer-recovery/evidence";
pub const RECOVERY_BYTES: usize = 2048;
pub const RECOVERY_ACK_BYTES: usize = 256;

/// The producer serializes this observation separately from the original v2 receipt.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct WorldTransferRecoveryEvidence {
    contract_version: u8,
    operation: &'static str,
    source_authority: String,
    operation_id: String,
    current_recovery_generation: String,
    recovery_event_id: String,
    intent_sha256: String,
    original_receipt: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoveryAck {
    contract_version: u8,
    evidence_sha256: String,
}

impl WorldTransferRecoveryEvidence {
    pub fn survived(
        source: &str,
        operation_id: &str,
        generation: u64,
        recovery_event_id: String,
        intent: &[u8],
        original: Vec<u8>,
    ) -> Result<Self, SourceError> {
        use serde_json::Value;
        let receipt = PublishCharacterCommandReceiptV2::decode(&original)?;
        if !source_authority_valid(source)
            || !uuid_v7(operation_id)
            || !uuid_v7(&recovery_event_id)
            || receipt.field("source_authority").and_then(Value::as_str) != Some(source)
            || receipt.field("operation_id").and_then(Value::as_str) != Some(operation_id)
            || receipt.field("command").and_then(Value::as_str) != Some(WORLD_TRANSFER_COMMAND)
            || receipt
                .field("recovery_generation")
                .and_then(Value::as_str)
                .and_then(counter)
                .is_none_or(|previous| previous >= generation)
        {
            return Err(SourceError::InvalidInput);
        }
        Ok(Self {
            contract_version: 1,
            operation: "PublishWorldTransferRecoveryEvidenceV1",
            source_authority: source.into(),
            operation_id: operation_id.into(),
            current_recovery_generation: generation.to_string(),
            recovery_event_id,
            intent_sha256: sha256(intent),
            original_receipt: String::from_utf8(original).map_err(|_| SourceError::InvalidInput)?,
        })
    }

    pub(crate) fn encode(&self) -> Result<String, SourceError> {
        let body = serde_json::to_string(self).map_err(|_| SourceError::InvalidInput)?;
        if body.len() > RECOVERY_BYTES {
            return Err(SourceError::CapacityExceeded);
        }
        Ok(body)
    }

    pub(crate) fn verify_ack(body: &str, raw: &[u8]) -> Result<(), SourceError> {
        if raw.len() > RECOVERY_ACK_BYTES {
            return Err(SourceError::CapacityExceeded);
        }
        let ack: RecoveryAck =
            serde_json::from_slice(raw).map_err(|_| SourceError::InvalidInput)?;
        if ack.contract_version != 1 || ack.evidence_sha256 != sha256(body.as_bytes()) {
            return Err(SourceError::InvalidInput);
        }
        Ok(())
    }
}

fn sha256(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum WorldTransferReceiptEvidence {
    /// Input could not identify an eligible reconciliation read.
    NotIssued,
    /// The authority or its stored evidence could not be verified.
    ReadFailed,
    /// The original move might have been issued. Keep the reservation held.
    IssuedUnknown,
    /// The requested binding contradicts the authoritative operation.
    Conflict,
    /// The original committed receipt in the current recovery generation.
    Committed(Vec<u8>),
    /// The original current-generation receipt that irrevocably decided no effect.
    Rejected {
        receipt: Vec<u8>,
        result_code: String,
    },
    /// A previous decision survived and was verified under the successor fence.
    Recovered(Box<WorldTransferRecoveryEvidence>),
}
