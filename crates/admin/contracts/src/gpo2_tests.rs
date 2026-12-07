use crate::{
    ACTIVE_NODE_OPERATIONS, BroadcastPublishParams, BroadcastPublishResult, ErrorCode, NodeCommand,
    Operation, Request, Response, RiskClass, Status, WireError, digest, parse_json,
    verify_signature,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use serde_json::{Value, json};

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../docs/contracts/admin-control/v1/fixtures/gpo-2/",
            $name,
            ".json"
        ))
    };
}

#[test]
fn gpo2_broadcast_signed_fixtures_match_closed_adm_wire() -> Result<(), WireError> {
    let signer = parse_json(fixture!("signer"))?;
    let key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(signer["public_key"].as_str().ok_or("fixture has no key")?)?
        .try_into()
        .map_err(|_| "fixture has invalid key length")?;
    let key = VerifyingKey::from_bytes(&key)?;
    let op = Operation::WorldBroadcastPublish;
    let preview_request: Request =
        serde_json::from_value(parse_json(fixture!("preview-request"))?)?;
    let params: BroadcastPublishParams = serde_json::from_value(preview_request.params.clone())?;
    for (body, dry_run) in [
        (fixture!("preview-request").as_slice(), true),
        (fixture!("publish-request").as_slice(), false),
    ] {
        let value = parse_json(body)?;
        let request: Request = serde_json::from_value(value)?;
        verify_signature(&request, &request.signature, &key)?;
        assert_eq!(request.operation, op.name());
        assert_eq!(request.operation_version, 1);
        assert_eq!(request.actor.permission, op.permission());
        assert_eq!(request.dry_run, dry_run);
        op.validate_versioned_params(request.operation_version, &request.params)?;
        op.validate_target(&request.target)?;
        assert!(matches!(
            NodeCommand::decode(&request),
            Ok(NodeCommand::WorldBroadcastPublish(_))
        ));
    }
    for (body, is_preview) in [
        (fixture!("preview-result").as_slice(), true),
        (fixture!("scheduled-result").as_slice(), false),
    ] {
        let value = parse_json(body)?;
        let response: Response = serde_json::from_value(value.clone())?;
        verify_signature(&response, &response.signature, &key)?;
        assert_eq!(response.status, Status::Succeeded);
        op.validate_result(&value["result"])?;
        let result: BroadcastPublishResult = serde_json::from_value(value["result"].clone())?;
        assert_eq!(
            matches!(result, BroadcastPublishResult::Preview { .. }),
            is_preview
        );

        if let BroadcastPublishResult::Preview {
            preview,
            preview_digest,
        } = result
        {
            assert_eq!(
                preview.intent_digest(
                    &preview_request,
                    preview_request
                        .reason
                        .as_ref()
                        .ok_or("fixture has no case reason")?,
                    &params.audience,
                    &params.message,
                )?,
                preview_digest,
            );
            assert_eq!(digest(&preview.rendered_message)?, preview.message_digest);
            assert_eq!(
                response
                    .dry_run_preview
                    .ok_or("fixture has no ADM preview")?
                    .digest,
                preview_digest,
            );
        }
        let mut invalid = value["result"].clone();
        invalid["unexpected"] = json!(true);
        assert!(op.validate_result(&invalid).is_err());
    }
    let refusals: Vec<Value> = serde_json::from_value(parse_json(fixture!("refusals"))?)?;
    let expected = [
        ErrorCode::AdmBusy,
        ErrorCode::AdmControlMissing,
        ErrorCode::AdmExpired,
        ErrorCode::AdmForbidden,
        ErrorCode::AdmIdempotencyConflict,
        ErrorCode::AdmInternal,
        ErrorCode::AdmInvalidParams,
        ErrorCode::AdmPreviewStale,
        ErrorCode::AdmRiskClassMismatch,
        ErrorCode::AdmTargetUnavailable,
        ErrorCode::AdmUnknownOperation,
        ErrorCode::AudienceNotAllowed,
        ErrorCode::BroadcastExpired,
        ErrorCode::BroadcastRateLimited,
        ErrorCode::MessageInvalid,
        ErrorCode::TemplateStale,
    ];
    assert_eq!(refusals.len(), expected.len());
    for (body, code) in refusals.into_iter().zip(expected) {
        let response: Response = serde_json::from_value(body)?;
        verify_signature(&response, &response.signature, &key)?;
        let error = response.error.ok_or("missing refusal")?;
        assert_eq!(error.code, code);
        assert_eq!(error.retryable, code.retryable());
        assert_eq!(
            response.status,
            if code == ErrorCode::AdmExpired {
                Status::Expired
            } else {
                Status::Rejected
            }
        );
    }
    Ok(())
}

#[test]
fn gpo2_broadcast_rejects_ambiguous_audience_and_message_fields() -> Result<(), WireError> {
    let request: Request = serde_json::from_value(parse_json(fixture!("preview-request"))?)?;
    let op = Operation::WorldBroadcastPublish;
    for (key, invalid) in [
        (
            "audience",
            json!({"kind":"WORLD","channel_id":request.params["audience"]["channel_id"]}),
        ),
        ("audience", json!({"kind":"CHANNEL","channel_id":"1"})),
        (
            "message",
            json!({"kind":"TEXT","text":"Hello","template_id":"market"}),
        ),
        ("message", json!({"kind":"TEMPLATE","text":"Hello"})),
    ] {
        let mut params = request.params.clone();
        params[key] = invalid;
        let candidate = Request {
            params,
            ..request.clone()
        };
        assert!(
            matches!(
                NodeCommand::decode(&candidate),
                Err(ErrorCode::AdmInvalidParams)
            ),
            "{:?}",
            candidate.params
        );
    }
    let mut target = request.target;
    target.node_id = target.world_id.clone();
    assert!(op.validate_target(&target).is_err());
    Ok(())
}

#[test]
fn gpo2_broadcast_has_its_own_r3_adm_operation() -> Result<(), WireError> {
    let operation =
        Operation::parse("world.broadcast.publish").ok_or("GPO-2 missing from ADM catalog")?;
    assert_eq!(operation.permission(), "game.world.broadcast");
    assert_eq!(operation.minimum(), RiskClass::R3);
    assert!(operation.supports_version(1));
    assert!(!operation.supports_version(2));
    assert!(!ACTIVE_NODE_OPERATIONS.contains(&operation));
    Ok(())
}
