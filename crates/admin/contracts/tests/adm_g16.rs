use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    ErrorCode, Request, Response, RiskClass, Status, WireError, WorldLifecycleCommand,
    WorldLifecycleResult, parse_json, verify_signature, world_lifecycle_schemas,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/contracts/admin-control/v1/fixtures/adm-g16")
}

fn vector(operation: &str) -> Result<Value, WireError> {
    Ok(parse_json(&fs::read(
        root().join(format!("{operation}.json")),
    )?)?)
}

fn key(encoded: &Value) -> Result<VerifyingKey, WireError> {
    let bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(encoded.as_str().ok_or("missing fixture key")?)?
        .try_into()
        .map_err(|_| "wrong fixture key length")?;
    Ok(VerifyingKey::from_bytes(&bytes)?)
}

fn signed_exchange(operation: &str) -> Result<WorldLifecycleResult, WireError> {
    let vector = vector(operation)?;
    let platform_key = key(&vector["platform_public_key"])?;
    let game_key = key(&vector["game_public_key"])?;
    let preview_request: Request = serde_json::from_value(vector["preview"]["request"].clone())?;
    let execution: Request = serde_json::from_value(vector["execute"]["request"].clone())?;

    assert_eq!(execution.operation, operation);
    assert_eq!(execution.risk_class, RiskClass::R4);
    assert_eq!(execution.actor.permission, "game.world.admin");
    assert_ne!(
        preview_request.admin_operation_id,
        execution.admin_operation_id
    );

    for (phase, request) in [("preview", &preview_request), ("execute", &execution)] {
        verify_signature(request, &request.signature, &platform_key)?;
        let response = &vector[phase]["response"];
        verify_signature(
            response,
            response["signature"].as_str().ok_or("missing signature")?,
            &game_key,
        )?;
        assert_eq!(response["request_id"], request.request_id);
        assert_eq!(response["admin_operation_id"], request.admin_operation_id);
        assert_eq!(response["status"], "succeeded");
        assert!(response["error"].is_null());
    }
    let dry_run = WorldLifecycleCommand::decode(&preview_request).map_err(|e| format!("{e:?}"))?;
    let execution = WorldLifecycleCommand::decode(&execution).map_err(|e| format!("{e:?}"))?;
    assert!(dry_run.is_dry_run());
    assert!(!execution.is_dry_run());
    assert_eq!(dry_run.world_id().as_str(), execution.world_id().as_str());

    let preview_response = &vector["preview"]["response"];
    assert!(preview_response["result"].is_null());
    let preview = dry_run.decode_preview(&preview_response["dry_run_preview"])?;
    assert_eq!(execution.preview_digest(), Some(preview.digest.as_str()));
    assert_eq!(preview.effects.len(), 3);
    assert!(
        execution
            .decode_preview(&preview_response["dry_run_preview"])
            .is_err()
    );

    let reply = &vector["execute"]["response"];
    assert!(reply["dry_run_preview"].is_null());
    assert!(dry_run.decode_success(&reply["result"]).is_err());
    execution.decode_success(&reply["result"])
}

#[test]
fn world_create_signed_exchange() -> Result<(), WireError> {
    assert!(matches!(
        signed_exchange("world.create")?,
        WorldLifecycleResult::Created(_)
    ));
    Ok(())
}

#[test]
fn world_retire_signed_exchange() -> Result<(), WireError> {
    assert!(matches!(
        signed_exchange("world.retire")?,
        WorldLifecycleResult::Retired(_)
    ));
    Ok(())
}

#[test]
fn lifecycle_rejects_bad_target_params_version_and_preview_phase() -> Result<(), WireError> {
    for operation in ["world.create", "world.retire"] {
        let vector = vector(operation)?;
        let request: Request = serde_json::from_value(vector["execute"]["request"].clone())?;

        for (field, value) in [
            ("world_id", json!(request.target.world_id)),
            ("channel_id", json!("01946e8e-0ad0-7a00-8000-000000000020")),
            ("registry_snapshot_digest", json!("not-a-digest")),
        ] {
            let mut invalid = request.clone();
            invalid.params[field] = value;
            assert_eq!(
                WorldLifecycleCommand::decode(&invalid).err(),
                Some(ErrorCode::AdmInvalidParams),
                "{operation} {field}"
            );
        }

        let mut invalid = request.clone();
        invalid.target.node_id = Some("01946e8e-0ad0-7a00-8000-000000000090".into());
        assert_eq!(
            WorldLifecycleCommand::decode(&invalid).err(),
            Some(ErrorCode::AdmInvalidParams)
        );
        invalid = request.clone();
        invalid.target.world_id = Some("01946e8e-0ad0-4a00-8000-000000000010".into());
        assert_eq!(
            WorldLifecycleCommand::decode(&invalid).err(),
            Some(ErrorCode::AdmInvalidParams)
        );
        invalid = request.clone();
        invalid.dry_run = true;
        assert_eq!(
            WorldLifecycleCommand::decode(&invalid).err(),
            Some(ErrorCode::AdmInvalidParams)
        );
        invalid = request.clone();
        invalid.params["preview_digest"] = Value::Null;
        assert_eq!(
            WorldLifecycleCommand::decode(&invalid).err(),
            Some(ErrorCode::AdmPreviewStale)
        );
        invalid = request;
        invalid.operation_version = 2;
        assert_eq!(
            WorldLifecycleCommand::decode(&invalid).err(),
            Some(ErrorCode::AdmUnknownOperation)
        );
    }
    Ok(())
}

#[test]
fn lifecycle_success_is_closed_and_correlated_to_the_requested_world() -> Result<(), WireError> {
    let create = vector("world.create")?;
    let retire = vector("world.retire")?;
    for (current, other) in [(&create, &retire), (&retire, &create)] {
        let request: Request = serde_json::from_value(current["execute"]["request"].clone())?;
        let command = WorldLifecycleCommand::decode(&request).map_err(|e| format!("{e:?}"))?;
        let success = &current["execute"]["response"]["result"];
        assert!(command.decode_success(success).is_ok());
        assert!(
            command
                .decode_success(&other["execute"]["response"]["result"])
                .is_err()
        );
        let mut invalid = success.clone();
        invalid["registry_status"] = json!("ready");
        assert!(command.decode_success(&invalid).is_err());
        invalid = success.clone();
        invalid["world_id"] = json!("01946e8e-0ad0-7a00-8000-000000000011");
        assert!(command.decode_success(&invalid).is_err());
    }
    Ok(())
}

#[test]
fn lifecycle_operation_schemas_are_pinned_separately() -> Result<(), WireError> {
    let schemas = world_lifecycle_schemas()?;
    assert_eq!(schemas.len(), 4);
    for (file, schema) in schemas {
        let path = root().join(&file);
        if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_some() {
            fs::write(&path, &schema)?;
        }
        assert_eq!(fs::read_to_string(path)?, schema, "{file}");
    }
    Ok(())
}

#[test]
fn lifecycle_stale_preview_refusals_use_the_adm_envelope() -> Result<(), WireError> {
    for operation in ["world.create", "world.retire"] {
        let vector = vector(operation)?;
        let rejected = &vector["stale_preview"];
        let request: Request = serde_json::from_value(rejected["request"].clone())?;
        let response: Response = serde_json::from_value(rejected["response"].clone())?;
        verify_signature(
            &request,
            &request.signature,
            &key(&vector["platform_public_key"])?,
        )?;
        verify_signature(
            &response,
            &response.signature,
            &key(&vector["game_public_key"])?,
        )?;
        assert_eq!(request.operation, operation);
        assert_eq!(response.request_id, request.request_id);
        assert_eq!(response.admin_operation_id, request.admin_operation_id);
        assert_eq!(response.status, Status::Rejected);
        assert!(response.result.is_none() && response.dry_run_preview.is_none());
        let error = response.error.ok_or("missing refusal")?;
        assert_eq!(error.code, ErrorCode::AdmPreviewStale);
        assert_eq!(error.retryable, error.code.retryable());
    }
    Ok(())
}

#[test]
fn lifecycle_preview_requires_a_world_and_distinct_ordered_channel_ids() -> Result<(), WireError> {
    for operation in ["world.create", "world.retire"] {
        let vector = vector(operation)?;
        let request: Request = serde_json::from_value(vector["preview"]["request"].clone())?;
        let command = WorldLifecycleCommand::decode(&request).map_err(|e| format!("{e:?}"))?;
        let preview = &vector["preview"]["response"]["dry_run_preview"];
        let world = &preview["effects"][0];
        let first = &preview["effects"][1];
        let second = &preview["effects"][2];

        for effects in [
            json!([]),
            json!([first, world, second]),
            json!([world, second, first]),
            json!([world, first, first]),
            json!([world, {"aggregate":"channel","id":world["id"],"before_revision":null,"after_revision":null}]),
        ] {
            let mut invalid = preview.clone();
            invalid["effects"] = effects;
            assert!(command.decode_preview(&invalid).is_err());
        }
    }
    Ok(())
}
