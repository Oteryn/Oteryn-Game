use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{
    Operation, OperationResult, PendingAccountResult, Request, Response, ResultSchemaRevision,
    StaffEnforcement, StaffResult, StaffResultKind, Status, WireError, canonical,
    is_platform_account_pending, sign,
};
use serde_json::{Value, json};

#[test]
fn staff_success_variants_are_closed_and_revision_two_only() -> Result<(), WireError> {
    use Operation::*;
    use StaffResultKind::*;
    let key = SigningKey::from_bytes(&[11; 32]);
    for (operation, kind) in [
        (StaffBan, TemporaryBan),
        (StaffBan, PermanentBan),
        (StaffNamelock, Namelocked),
        (StaffNotation, NotationRecorded),
        (StaffUnban, Unbanned),
        (StaffWarning, WarningRecorded),
    ] {
        let mut response: Response = serde_json::from_value(json!({
            "request_id": "019a5620-0000-7000-8000-000000000001",
            "admin_operation_id": "019a5620-0000-7000-8000-000000000002",
            "status": "succeeded",
            "game_ledger_id": "019a5620-0000-7000-8000-000000000003",
            "audit_event_ids": [],
            "completed_at": "2026-12-07T10:00:00Z",
            "agent_id": "game-admin", "agent_build": "release", "signature": ""
        }))?;
        response.result = Some(OperationResult::Staff(StaffResult {
            staff_result: kind,
            enforcement: StaffEnforcement::Applied,
            sanction_id: "ticket-relative-staff-sanction".into(),
            sanction_revision: 42,
            evidence_refs: vec!["staff-evidence-ref".into()],
        }));
        response.signature = sign(&response, &key)?;
        let body = serde_json::to_value(&response)?;
        operation.validate_versioned_result(1, &body["result"])?;
        let mut extra = body["result"].clone();
        extra["reason"] = json!("private");
        assert!(operation.validate_versioned_result(1, &extra).is_err());
        let other = if operation == StaffWarning {
            StaffBan
        } else {
            StaffWarning
        };
        assert!(other.validate_versioned_result(1, &body["result"]).is_err());
        assert!(ResultSchemaRevision::V1.encode(body.clone(), &key).is_err());
        assert!(
            ResultSchemaRevision::V1
                .decode(body.clone(), &key.verifying_key())
                .is_err()
        );
        let wire = ResultSchemaRevision::V2.encode(body, &key)?;
        let decoded = ResultSchemaRevision::V2.decode(wire, &key.verifying_key())?;
        assert!(
            matches!(decoded.result, Some(OperationResult::Staff(r)) if r.staff_result == kind)
        );
    }
    Ok(())
}

#[test]
fn platform_pending_account_result_has_an_exact_signed_replay_frame() -> Result<(), WireError> {
    let key = SigningKey::from_bytes(&[11; 32]);
    let vector: Value = serde_json::from_slice(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/vectors/phase-2/sanction.ban.account-valid.json"
    ))?;
    let mut request: Request = serde_json::from_value(vector["request"].clone())?;
    request.operation = Operation::StaffBan.name().into();
    let ledger = "019a5620-0000-7000-8000-000000000001";
    let frame = || -> Result<Value, WireError> {
        let pending = PendingAccountResult::PlatformAccountEnforcement.sign(
            &request,
            "game-admin",
            "release",
            Some(ledger.into()),
            &key,
        )?;
        let pending = serde_json::to_value(pending)?;
        assert!(
            ResultSchemaRevision::V1
                .encode(pending.clone(), &key)
                .is_err()
        );
        ResultSchemaRevision::V2.encode(pending, &key)
    };
    let wire = frame()?;
    assert!(is_platform_account_pending(&wire));
    assert_eq!(canonical(&wire)?, canonical(&frame()?)?);
    let pending = ResultSchemaRevision::V2.decode(wire.clone(), &key.verifying_key())?;
    assert_eq!(pending.status, Status::InProgress);
    assert!(pending.result.is_none() && pending.completed_at.is_none());
    assert_eq!(pending.game_ledger_id.as_deref(), Some(ledger));
    let mut tampered = wire;
    tampered["progress"]["step"] = json!(2);
    assert!(
        ResultSchemaRevision::V2
            .decode(tampered, &key.verifying_key())
            .is_err()
    );
    request.dry_run = true;
    assert!(
        PendingAccountResult::PlatformAccountEnforcement
            .sign(&request, "game-admin", "release", Some(ledger.into()), &key)
            .is_err()
    );
    Ok(())
}
