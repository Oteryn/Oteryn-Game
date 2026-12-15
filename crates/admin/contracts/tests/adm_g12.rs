use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    ErrorCode, NodeCommand, NodeResult, Operation, Request, RiskClass, WireError, parse_json,
    signed_bytes, verify_signature,
};
use serde_json::{Value, json};

fn request() -> Result<Request, WireError> {
    let vector = parse_json(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/market.offer.cancel.request.json"
    ))?;
    let request: Request = serde_json::from_value(vector["request"].clone())?;
    let signer = &vector["trusted_signers"][0];
    let key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(signer["public_key"].as_str().ok_or("missing fixture key")?)?
        .try_into()
        .map_err(|_| "invalid fixture key size")?;
    assert_eq!(signer["key_id"], request.signer_key_id);
    assert_eq!(
        json!(String::from_utf8(signed_bytes(&request)?)?),
        vector["canonical_signed_utf8"]
    );
    verify_signature(
        &request,
        &request.signature,
        &VerifyingKey::from_bytes(&key)?,
    )?;
    Ok(request)
}

#[test]
fn market_cancel_v1_decodes_at_the_node_boundary() -> Result<(), WireError> {
    let mut request = request()?;
    let operation = Operation::parse(&request.operation).ok_or("market cancellation missing")?;
    assert_eq!(operation.permission(), "game.economy.moderate");
    assert_eq!(operation.minimum(), RiskClass::R2);
    assert!(NodeCommand::decode(&request).is_ok());

    let offer = request.params["offer_id"].clone();
    let params = request.params.clone();
    for invalid in [
        json!({}),
        json!({"offer_id": 42}),
        json!({"offer_id": "01909b22-2b1a-48e1-8409-09538a52e144"}),
        json!({"offer_id": offer, "force": true}),
        json!({"offer_id": offer, "preview_digest": "abc"}),
        json!({"offer_id": offer, "preview_digest": "A".repeat(42) + "B"}),
    ] {
        request.params = invalid;
        assert!(matches!(
            NodeCommand::decode(&request),
            Err(ErrorCode::AdmInvalidParams)
        ));
    }
    request.params = params;
    request.params["preview_digest"] = json!(oteryn_admin_contracts::digest(&offer)?);
    assert!(NodeCommand::decode(&request).is_ok());
    let world = request.target.world_id.take();
    assert!(matches!(
        NodeCommand::decode(&request),
        Err(ErrorCode::AdmInvalidParams)
    ));
    request.target.world_id = world;
    request.target.character_id = Some("01909b22-2b1a-78e1-8409-09538a52e147".into());
    assert!(matches!(
        NodeCommand::decode(&request),
        Err(ErrorCode::AdmInvalidParams)
    ));
    request.target.character_id = None;
    request.operation_version = 2;
    assert!(matches!(
        NodeCommand::decode(&request),
        Err(ErrorCode::AdmUnknownOperation)
    ));
    Ok(())
}

#[test]
fn market_cancel_v1_returns_closed_native_settlement_dispositions() -> Result<(), WireError> {
    let request = request()?;
    let operation = Operation::parse(&request.operation).ok_or("market cancellation missing")?;
    let results: Vec<Value> = serde_json::from_slice(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/market.offer.cancel.results.json"
    ))?;
    for mut result in results {
        operation.validate_result(&result)?;
        let wrapped = json!({"operation": request.operation, "result": result});
        let decoded: NodeResult = serde_json::from_value(wrapped.clone())?;
        assert_eq!(serde_json::to_value(decoded)?, wrapped);
        let mut additional = result.clone();
        additional["unexpected"] = json!(true);
        assert!(operation.validate_result(&additional).is_err());
        let amount = if result["outcome"] == "items_returned" {
            "item_units"
        } else {
            "gold"
        };
        result[amount] = json!(0);
        assert!(operation.validate_result(&result).is_err());
        result[amount] = if amount == "item_units" {
            json!(64_001)
        } else {
            json!(1_000_000_000_000_u64)
        };
        assert!(operation.validate_result(&result).is_err());
    }
    Ok(())
}
