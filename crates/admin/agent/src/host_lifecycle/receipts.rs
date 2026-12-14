//! Verify runtime drain/save receipt reads from the GPO-0 effect ledger.
//! This establishes durable completion only. The transition owner still
//! verifies current assignment, drain generation, save revision and sealing.

use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    EffectLedgerReceipt, EffectLedgerStatus, ErrorCode, NodeReceipt, NodeResult, Operation,
    Request, SignedEffectLedger, effect_command_digest,
};
use uuid::Uuid;

pub enum RuntimeReceipt {
    NotIssued(ErrorCode),
    ReadFailed,
    IssuedUnknown,
    Committed(Box<NodeReceipt>),
}

/// The route and operation expected by the host owner. The original request
/// is resolved from Game control's authenticated delivery record.
pub struct ReceiptExpectation<'a> {
    pub issuer: &'a str,
    pub agent_id: &'a str,
    pub owner_epoch: u64,
    pub operation: Operation,
    pub original: &'a Request,
    pub world_id: Uuid,
    pub node_id: Uuid,
}

/// Verify the closed proof GPO-0 returns from its durable ledger read, using a
/// pinned Game result key. Missing evidence cannot prove non-issuance.
pub fn verify_runtime_receipt(
    proof: Option<SignedEffectLedger>,
    result_key: &VerifyingKey,
    expected: &ReceiptExpectation<'_>,
) -> RuntimeReceipt {
    let Some(proof) = proof else {
        return RuntimeReceipt::IssuedUnknown;
    };
    let original = expected.original;
    if proof.verify(result_key).is_err()
        || !matches!(
            expected.operation,
            Operation::NodeDrain | Operation::WorldSaveNow
        )
        || original.operation != expected.operation.name()
        || original.dry_run
        || !matches!(oteryn_admin_contracts::NodeCommand::decode(original), Ok(command)
            if matches!(command, oteryn_admin_contracts::NodeCommand::NodeDrain(_) | oteryn_admin_contracts::NodeCommand::WorldSaveNow(_)))
        || uuid(original.target.world_id.as_deref()) != Some(expected.world_id)
        || uuid(original.target.node_id.as_deref()) != Some(expected.node_id)
    {
        return RuntimeReceipt::ReadFailed;
    }
    let evidence = proof.evidence;
    if evidence.issuer != expected.issuer
        || evidence.current_agent_id != expected.agent_id
        || evidence.current_owner_epoch != expected.owner_epoch
        || evidence.admin_operation_id != original.admin_operation_id
        || evidence.request_id != original.request_id
        || effect_command_digest(original).ok().as_ref() != Some(&evidence.intent_digest)
    {
        return RuntimeReceipt::ReadFailed;
    }
    match (evidence.status, evidence.receipt) {
        (EffectLedgerStatus::IssuedUnknown, None) => RuntimeReceipt::IssuedUnknown,
        (EffectLedgerStatus::NoEffect, Some(EffectLedgerReceipt::NoEffect(receipt))) => {
            RuntimeReceipt::NotIssued(receipt.reason)
        }
        (EffectLedgerStatus::Committed, Some(EffectLedgerReceipt::Node(receipt)))
            if receipt.preview.is_none()
                && receipt.result.operation() == expected.operation
                && uuid(Some(&receipt.ledger_id)).is_some()
                && crate::policy::timestamp(&receipt.completed_at).is_some()
                && completed(&receipt.result) =>
        {
            RuntimeReceipt::Committed(receipt)
        }
        _ => RuntimeReceipt::ReadFailed,
    }
}

fn uuid(value: Option<&str>) -> Option<Uuid> {
    Uuid::parse_str(value?).ok()
}

fn completed(result: &NodeResult) -> bool {
    match result {
        NodeResult::NodeDrain(receipt) => {
            receipt.admission_closed && receipt.gameplay_sealed && receipt.sessions_remaining == 0
        }
        NodeResult::WorldSaveNow(receipt) => {
            uuid(Some(&receipt.save_receipt_id)).is_some()
                && crate::policy::timestamp(&receipt.saved_at).is_some()
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
