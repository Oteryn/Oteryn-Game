use crate::{
    CONTRACT, Kind, Operation, Request, Response, RiskClass, Status, Target, WireError, parse_json,
    schemas, verify_signature,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use serde_json::{Value, json};
use std::{fs, path::Path};

const FIXTURES: [&str; 3] = [
    include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g18/db.migrations.apply.json"
    ),
    include_str!("../../../../docs/contracts/admin-control/v1/fixtures/adm-g18/db.restore.json"),
    include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g18/player.character.restore.json"
    ),
];

fn fixtures() -> impl Iterator<Item = serde_json::Result<Value>> {
    FIXTURES
        .into_iter()
        .map(|fixture| parse_json(fixture.as_bytes()))
}

fn operation(fixture: &Value) -> Result<Operation, WireError> {
    let name = fixture["execute_request"]["operation"]
        .as_str()
        .ok_or("missing operation")?;
    Operation::parse(name).ok_or_else(|| format!("{name} missing from catalog").into())
}

fn key(keys: &Value, name: &str) -> Result<VerifyingKey, WireError> {
    let encoded = keys[name].as_str().ok_or("missing fixture public key")?;
    let bytes = URL_SAFE_NO_PAD
        .decode(encoded)?
        .try_into()
        .map_err(|_| "wrong fixture public key length")?;
    Ok(VerifyingKey::from_bytes(&bytes)?)
}

#[test]
fn adm_g18_catalog_registers_all_restore_operations() -> Result<(), WireError> {
    let mut missing = Vec::new();
    for fixture in fixtures() {
        let fixture = fixture?;
        let name = fixture["execute_request"]["operation"]
            .as_str()
            .ok_or("missing operation")?;
        if Operation::parse(name).is_none() {
            missing.push(name.to_owned());
        }
    }
    assert!(
        missing.is_empty(),
        "missing restore operations: {missing:?}"
    );
    Ok(())
}

#[test]
fn adm_g18_catalog_round_trips_restore_previews_and_results() -> Result<(), WireError> {
    let keys: Value = serde_json::from_str(include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g18/test-keys.json"
    ))?;
    let platform = key(&keys, "platform")?;
    let agent = key(&keys, "agent")?;

    for fixture in fixtures() {
        let fixture = fixture?;
        let operation = operation(&fixture)?;
        assert_eq!(operation.minimum(), RiskClass::R4);
        assert_eq!(operation.kind(), Kind::Command);
        let dry_run: Request = serde_json::from_value(fixture["dry_run_request"].clone())?;
        let execute: Request = serde_json::from_value(fixture["execute_request"].clone())?;
        assert!(dry_run.dry_run);
        assert!(!execute.dry_run);
        assert_ne!(dry_run.admin_operation_id, execute.admin_operation_id);
        for request in [&dry_run, &execute] {
            verify_signature(request, &request.signature, &platform)?;
            assert_eq!(request.contract, CONTRACT);
            assert_eq!(request.operation, operation.name());
            assert_eq!(request.risk_class, operation.minimum());
            assert_eq!(request.kind, operation.kind());
            assert_eq!(request.actor.permission, operation.permission());
            assert_eq!(request.operation_version, 1);
            operation.validate_versioned_params(request.operation_version, &request.params)?;
            operation.validate_target(&request.target)?;
        }

        let preview: Response = serde_json::from_value(fixture["dry_run_response"].clone())?;
        let committed: Response = serde_json::from_value(fixture["committed_response"].clone())?;
        for (response, request) in [(&preview, &dry_run), (&committed, &execute)] {
            verify_signature(response, &response.signature, &agent)?;
            assert_eq!(response.request_id, request.request_id);
            assert_eq!(response.admin_operation_id, request.admin_operation_id);
            assert_eq!(response.status, Status::Succeeded);
            assert!(response.error.is_none());
        }
        assert_eq!(fixture["dry_run_response"]["result"], Value::Null);
        assert!(preview.result.is_none());
        let impact = preview.dry_run_preview.ok_or("missing dry-run preview")?;
        let mut previewed_intent = execute.params;
        let execution_digest = previewed_intent
            .as_object_mut()
            .ok_or("missing execution params object")?
            .remove("preview_digest");
        assert_eq!(execution_digest, Some(json!(impact.digest)));
        assert_eq!(previewed_intent, dry_run.params);
        assert_eq!(execute.target, dry_run.target);
        assert!(!impact.effects.is_empty());

        assert!(committed.dry_run_preview.is_none());
        let result = &fixture["committed_response"]["result"];
        operation.validate_result(result)?;
        assert_eq!(&serde_json::to_value(committed.result)?, result);
    }

    Ok(())
}

#[test]
fn adm_g18_catalog_refuses_invalid_restore_bodies_and_targets() -> Result<(), WireError> {
    for fixture in fixtures() {
        let fixture = fixture?;
        let operation = operation(&fixture)?;
        let execute = &fixture["execute_request"];
        assert!(
            operation
                .validate_versioned_params(2, &execute["params"])
                .is_err()
        );
        for params in fixture["invalid_params"]
            .as_array()
            .ok_or("missing invalid params")?
        {
            assert!(
                operation.validate_versioned_params(1, params).is_err(),
                "{operation:?}: {params}"
            );
        }

        let mut result = fixture["committed_response"]["result"].clone();
        result["unexpected"] = json!(true);
        assert!(operation.validate_result(&result).is_err());

        let mut target: Target = serde_json::from_value(execute["target"].clone())?;
        target.node_id = Some("node-1".to_owned());
        assert!(operation.validate_target(&target).is_err());
        target.node_id = None;
        target.account_ref = Some("account-1".to_owned());
        assert!(operation.validate_target(&target).is_err());
        target.account_ref = None;
        if operation.name() == "player.character.restore" {
            target.world_id = None;
            assert!(operation.validate_target(&target).is_err());
            target.world_id = Some("w-antica".to_owned());
            target.character_id = None;
            assert!(operation.validate_target(&target).is_err());
        } else {
            target.world_id = Some("w-antica".to_owned());
            assert!(operation.validate_target(&target).is_err());
        }
    }
    Ok(())
}

#[test]
fn adm_g18_database_restore_validates_point_in_time_source() -> Result<(), WireError> {
    let fixture = parse_json(FIXTURES[1].as_bytes())?;
    let operation = operation(&fixture)?;
    let mut params = fixture["point_in_time_params"].clone();
    operation.validate_versioned_params(1, &params)?;
    params["source"]["restore_point"] = json!(1_795_867_200u64);
    assert!(operation.validate_versioned_params(1, &params).is_err());
    params["source"]["restore_point"] = Value::Null;
    assert!(operation.validate_versioned_params(1, &params).is_err());
    Ok(())
}

#[test]
fn adm_g18_exported_schemas_match_goldens() -> Result<(), WireError> {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-control/v1");
    for (path, schema) in schemas()? {
        if path == "result.schema.json"
            || path.starts_with("db.restore.")
            || path.starts_with("db.migrations.apply.")
            || path.starts_with("player.character.restore.")
        {
            let path = root.join(path);
            assert_eq!(fs::read_to_string(&path)?, schema, "{}", path.display());
        }
    }
    Ok(())
}
