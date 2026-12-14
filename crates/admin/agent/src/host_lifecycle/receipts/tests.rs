use super::*;
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{EffectLedgerEvidence, NoEffectReceipt, WireError};
use serde_json::json;

fn original(operation: Operation, world: Uuid, node: Uuid) -> Result<Request, WireError> {
    let now = "2026-12-07T10:00:00Z";
    Ok(serde_json::from_value(json!({
        "contract": oteryn_admin_contracts::CONTRACT,
        "request_id": Uuid::now_v7(),
        "admin_operation_id": Uuid::now_v7(),
        "operation": operation.name(),
        "operation_version": 1,
        "kind": "command",
        "target": { "world_id": world, "node_id": node, "character_id": null, "account_ref": null },
        "params": {},
        "dry_run": false,
        "actor": {
            "admin_id": "test-admin", "roles": [], "permission": operation.permission(),
            "mfa_at": now, "step_up_at": now, "ip_hash": "test", "session_ref": "test"
        },
        "reason": { "code": "maintenance", "text": "maintenance", "ticket_ref": null },
        "approvals": [],
        "risk_class": operation.minimum(),
        "issued_at": now,
        "expires_at": "2026-12-07T10:01:00Z",
        "nonce": "test-nonce",
        "signer_key_id": "test-platform-key",
        "signature": "test-fixture-request-body"
    }))?)
}

fn evidence(
    request: &Request,
    status: EffectLedgerStatus,
    receipt: Option<EffectLedgerReceipt>,
) -> Result<EffectLedgerEvidence, WireError> {
    Ok(EffectLedgerEvidence {
        contract: "oteryn.admin-effect-ledger.v1".into(),
        issuer: "platform/test".into(),
        admin_operation_id: request.admin_operation_id.clone(),
        intent_digest: effect_command_digest(request)?,
        request_id: request.request_id.clone(),
        original_agent_id: "game-admin-agent".into(),
        original_owner_epoch: 2,
        current_agent_id: "game-admin-agent".into(),
        current_owner_epoch: 3,
        status,
        receipt,
    })
}

fn runtime_receipt(
    original: &Request,
    result: serde_json::Value,
) -> Result<EffectLedgerReceipt, WireError> {
    Ok(EffectLedgerReceipt::Node(Box::new(serde_json::from_value(
        json!({
            "ledger_id": Uuid::now_v7(),
            "request_id": original.request_id,
            "operation_id": original.admin_operation_id,
            "completed_at": "2026-12-07T10:00:01Z",
            "preview": null,
            "result": { "operation": original.operation, "result": result }
        }),
    )?)))
}

#[test]
fn ledger_requires_the_exact_world_node_owner_and_completed_runtime_result() -> Result<(), WireError>
{
    let world = Uuid::now_v7();
    let node = Uuid::now_v7();
    let request = original(Operation::NodeDrain, world, node)?;
    let expected = ReceiptExpectation {
        issuer: "platform/test",
        agent_id: "game-admin-agent",
        owner_epoch: 3,
        operation: Operation::NodeDrain,
        original: &request,
        world_id: world,
        node_id: node,
    };
    let signing = SigningKey::from_bytes(&[21; 32]);
    let verifying = signing.verifying_key();
    let proof = |sessions_remaining| -> Result<_, WireError> {
        let result = json!({ "admission_closed": true, "gameplay_sealed": true, "sessions_remaining": sessions_remaining });
        let receipt = runtime_receipt(&request, result)?;
        SignedEffectLedger::issue(
            evidence(&request, EffectLedgerStatus::Committed, Some(receipt))?,
            &signing,
        )
    };
    assert!(matches!(
        verify_runtime_receipt(Some(proof(0)?), &verifying, &expected),
        RuntimeReceipt::Committed(_)
    ));
    assert!(matches!(
        verify_runtime_receipt(Some(proof(1)?), &verifying, &expected),
        RuntimeReceipt::ReadFailed
    ));
    let wrong_epoch = ReceiptExpectation {
        owner_epoch: 4,
        ..expected
    };
    assert!(matches!(
        verify_runtime_receipt(Some(proof(0)?), &verifying, &wrong_epoch),
        RuntimeReceipt::ReadFailed
    ));
    let wrong_node = ReceiptExpectation {
        node_id: world,
        ..expected
    };
    assert!(matches!(
        verify_runtime_receipt(Some(proof(0)?), &verifying, &wrong_node),
        RuntimeReceipt::ReadFailed
    ));
    let wrong_key = SigningKey::from_bytes(&[22; 32]).verifying_key();
    assert!(matches!(
        verify_runtime_receipt(Some(proof(0)?), &wrong_key, &expected),
        RuntimeReceipt::ReadFailed
    ));
    Ok(())
}

#[test]
fn save_receipt_does_not_turn_no_effect_or_unknown_issuance_into_completion()
-> Result<(), WireError> {
    let world = Uuid::now_v7();
    let node = Uuid::now_v7();
    let request = original(Operation::WorldSaveNow, world, node)?;
    let expected = ReceiptExpectation {
        issuer: "platform/test",
        agent_id: "game-admin-agent",
        owner_epoch: 3,
        operation: Operation::WorldSaveNow,
        original: &request,
        world_id: world,
        node_id: node,
    };
    let signing = SigningKey::from_bytes(&[21; 32]);
    let verifying = signing.verifying_key();
    let no_effect = EffectLedgerReceipt::NoEffect(NoEffectReceipt {
        ledger_id: Uuid::now_v7().to_string(),
        reason: ErrorCode::AdmForbidden,
        closed_at: "2026-12-07T10:00:01Z".into(),
    });
    let proof = SignedEffectLedger::issue(
        evidence(&request, EffectLedgerStatus::NoEffect, Some(no_effect))?,
        &signing,
    )?;
    assert!(matches!(
        verify_runtime_receipt(Some(proof), &verifying, &expected),
        RuntimeReceipt::NotIssued(ErrorCode::AdmForbidden)
    ));
    let proof = SignedEffectLedger::issue(
        evidence(&request, EffectLedgerStatus::IssuedUnknown, None)?,
        &signing,
    )?;
    assert!(matches!(
        verify_runtime_receipt(Some(proof), &verifying, &expected),
        RuntimeReceipt::IssuedUnknown
    ));
    let save = runtime_receipt(
        &request,
        json!({
            "save_receipt_id": Uuid::now_v7(), "saved_at": "2026-12-07T10:00:01Z"
        }),
    )?;
    let proof = SignedEffectLedger::issue(
        evidence(&request, EffectLedgerStatus::Committed, Some(save))?,
        &signing,
    )?;
    assert!(matches!(
        verify_runtime_receipt(Some(proof), &verifying, &expected),
        RuntimeReceipt::Committed(_)
    ));
    Ok(())
}
