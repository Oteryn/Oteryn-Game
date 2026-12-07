use oteryn_admin_contracts::{ErrorCode, NodeCommand, Operation, Request, WireError, parse_json};
use serde_json::json;

fn request() -> Result<Request, WireError> {
    Ok(serde_json::from_value(parse_json(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/request.json"
    ))?)?)
}

#[test]
fn outfit_correction_decodes_closed_v1_command() -> Result<(), WireError> {
    let request = request()?;
    let command = NodeCommand::decode(&request).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        serde_json::to_value(command)?,
        json!({"operation": request.operation, "params": request.params})
    );
    Ok(())
}

#[test]
fn outfit_correction_refuses_unknown_fields_and_bad_targets() -> Result<(), WireError> {
    let mut request = request()?;
    request.params["entitlement_grant"] = json!(true);
    assert_eq!(
        NodeCommand::decode(&request).err(),
        Some(ErrorCode::AdmInvalidParams)
    );

    let mut request = self::request()?;
    request.params["colours"] = json!([1, 2, 3]);
    assert_eq!(
        NodeCommand::decode(&request).err(),
        Some(ErrorCode::AdmInvalidParams)
    );

    let mut request = self::request()?;
    request.target.account_ref = None;
    assert_eq!(
        NodeCommand::decode(&request).err(),
        Some(ErrorCode::AdmInvalidParams)
    );
    Ok(())
}

#[test]
fn outfit_correction_requires_case_and_exact_r2_controls() -> Result<(), WireError> {
    let mut request = request()?;
    request.reason.as_mut().ok_or("fixture reason")?.ticket_ref = None;
    assert_eq!(
        NodeCommand::decode(&request).err(),
        Some(ErrorCode::AdmControlMissing)
    );

    let mut request = self::request()?;
    request.dry_run = true;
    assert_eq!(
        NodeCommand::decode(&request).err(),
        Some(ErrorCode::AdmInvalidParams)
    );
    Ok(())
}

#[test]
fn outfit_correction_is_unadvertised_without_effect_authority() -> Result<(), WireError> {
    let op = Operation::parse(&request()?.operation).ok_or("catalog operation missing")?;
    assert!(!oteryn_admin_contracts::ACTIVE_NODE_OPERATIONS.contains(&op));
    Ok(())
}

#[test]
fn outfit_correction_fixtures_verify_signed_closed_success_and_refusals() -> Result<(), WireError> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use ed25519_dalek::VerifyingKey;
    use oteryn_admin_contracts::{OperationResult, Response, Status, verify_signature};
    use serde_json::Value;

    let keys: Value = serde_json::from_slice(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/public-keys.json"
    ))?;
    let key = |name| -> Result<VerifyingKey, WireError> {
        let bytes: [u8; 32] = URL_SAFE_NO_PAD
            .decode(
                keys[name]["public_key"]
                    .as_str()
                    .ok_or("fixture public key")?,
            )?
            .try_into()
            .map_err(|_| "fixture Ed25519 key width")?;
        Ok(VerifyingKey::from_bytes(&bytes)?)
    };
    let request = request()?;
    assert_eq!(keys["request"]["key_id"], request.signer_key_id);
    verify_signature(&request, &request.signature, &key("request")?)?;
    let op = Operation::parse(&request.operation).ok_or("fixture operation")?;
    let result_key = key("result")?;
    let mut success: Value = serde_json::from_slice(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/succeeded.json"
    ))?;
    let response: Response = serde_json::from_value(success.clone())?;
    verify_signature(&response, &response.signature, &result_key)?;
    assert_eq!(response.status, Status::Succeeded);
    assert_eq!(response.admin_operation_id, request.admin_operation_id);
    assert_eq!(keys["result"]["agent_id"], response.agent_id);
    assert!(matches!(
        response.result,
        Some(OperationResult::CharacterOutfitCorrect(_))
    ));
    op.validate_result(&success["result"])?;
    success["result"]["snapshot_ref"] = json!("restricted-evidence");
    assert!(op.validate_result(&success["result"]).is_err());

    let refusals: std::collections::BTreeMap<String, Response> = serde_json::from_slice(
        include_bytes!("../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/refusals.json"),
    )?;
    assert_eq!(refusals.len(), 18);
    for (code, response) in refusals {
        verify_signature(&response, &response.signature, &result_key)?;
        assert_eq!(response.request_id, request.request_id);
        assert_eq!(response.admin_operation_id, request.admin_operation_id);
        assert!(response.result.is_none());
        let error = response.error.ok_or("missing refusal")?;
        assert_eq!(serde_json::to_value(error.code)?, code);
        assert_eq!(error.retryable, error.code.retryable());
        let status = if error.code == ErrorCode::AdmExpired {
            Status::Expired
        } else {
            Status::Rejected
        };
        assert_eq!(response.status, status);
    }
    Ok(())
}
