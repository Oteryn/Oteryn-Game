use super::*;
use serde_json::json;

const PREVIEW_REQUEST: &str =
    include_str!("../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/request.preview.json");
const EXECUTE_REQUEST: &str =
    include_str!("../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/request.execute.json");

#[test]
fn character_rescue_v1_decodes_at_the_node_boundary() -> Result<(), WireError> {
    let key = SigningKey::from_bytes(&[7; 32]).verifying_key();
    for wire in [PREVIEW_REQUEST, EXECUTE_REQUEST] {
        let request: Request = serde_json::from_str(wire)?;
        verify_signature(&request, &request.signature, &key)?;
        assert!(matches!(
            NodeCommand::decode(&request),
            Ok(NodeCommand::CharacterRescueTeleport(_))
        ));
    }
    Ok(())
}

#[test]
fn character_rescue_rejects_extra_fields_and_invalid_location_revision() -> Result<(), WireError> {
    let request: Request = serde_json::from_str(EXECUTE_REQUEST)?;
    for (field, value) in [
        ("world_id", json!(request.target.world_id)),
        ("position", json!({"x":1,"y":2,"z":3})),
        (
            "expected_location_revision",
            json!("1:18446744073709551616"),
        ),
        ("preview_digest", json!("malformed")),
    ] {
        let mut changed = request.clone();
        changed.params[field] = value;
        assert!(matches!(
            NodeCommand::decode(&changed),
            Err(ErrorCode::AdmInvalidParams)
        ));
    }
    let mut changed = request.clone();
    changed.operation_version = 2;
    assert!(matches!(
        NodeCommand::decode(&changed),
        Err(ErrorCode::AdmUnknownOperation)
    ));
    Ok(())
}

#[test]
fn character_rescue_fixtures_have_signed_closed_results() -> Result<(), WireError> {
    let key = SigningKey::from_bytes(&[7; 32]).verifying_key();
    let parse = |wire: &str| -> Result<Response, WireError> {
        let response: Response = serde_json::from_str(wire)?;
        verify_signature(&response, &response.signature, &key)?;
        Ok(response)
    };
    let preview = parse(include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/result.preview.json"
    ))?;
    let execute: Request = serde_json::from_str(EXECUTE_REQUEST)?;
    assert_eq!(preview.status, Status::Succeeded);
    assert!(preview.result.is_none());
    let proof = preview.dry_run_preview.ok_or("missing preview")?;
    assert_eq!(execute.params["preview_digest"], proof.digest);
    let evidence: Value = serde_json::from_str(include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/preview-digest.json"
    ))?;
    for wire in [PREVIEW_REQUEST, EXECUTE_REQUEST] {
        let request: Request = serde_json::from_str(wire)?;
        let params: CharacterRescueParams = serde_json::from_value(request.params.clone())?;
        assert_eq!(evidence["intent_digest"], params.intent_digest(&request)?);
    }
    assert_eq!(
        proof.digest,
        digest(&(
            "character.rescue.teleport.preview.v1",
            &evidence["issuer"],
            &evidence["intent_digest"],
            &evidence["placement_decision"],
        ))?
    );

    let succeeded = parse(include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/result.succeeded.json"
    ))?;
    assert!(succeeded.dry_run_preview.is_none());
    let Some(OperationResult::CharacterRescueTeleport(result)) = succeeded.result else {
        return Err("missing v1 relocation receipt".into());
    };
    assert_eq!(
        result.relocation_receipt.as_str(),
        execute.admin_operation_id
    );
    let mut extra = serde_json::to_value(result)?;
    extra["next_version_field"] = json!("v2-only");
    assert!(
        Operation::CharacterRescueTeleport
            .validate_result(&extra)
            .is_err()
    );

    let refusals: std::collections::BTreeMap<String, Value> = serde_json::from_str(include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/refusals.json"
    ))?;
    for (code, wire) in refusals {
        let refusal = parse(&wire.to_string())?;
        assert!(matches!(refusal.status, Status::Rejected | Status::Expired));
        assert!(refusal.result.is_none());
        assert!(refusal.dry_run_preview.is_none());
        let detail = refusal.error.ok_or("missing refusal")?;
        assert_eq!(json!(detail.code), code);
        assert_eq!(detail.retryable, detail.code.retryable());
    }
    Ok(())
}

#[test]
fn character_rescue_schemas_match_export() -> Result<(), WireError> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/contracts/admin-control/v1");
    for (name, schema) in schemas()? {
        let path = root.join(name);
        if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_some() {
            std::fs::write(&path, &schema)?;
        }
        assert_eq!(std::fs::read_to_string(path)?, schema);
    }
    Ok(())
}
