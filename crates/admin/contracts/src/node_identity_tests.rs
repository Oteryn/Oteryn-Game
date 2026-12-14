use crate::{
    Kind, Operation, Request, Response, RiskClass, Status, WireError, digest, parse_json,
    verify_signature,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use serde_json::{Value, json};

const ENROLL: &[u8] =
    include_bytes!("../../../../docs/contracts/admin-control/v1/fixtures/adm-g17/node.enroll.json");
const REMOVE: &[u8] =
    include_bytes!("../../../../docs/contracts/admin-control/v1/fixtures/adm-g17/node.remove.json");

fn operation(name: &str) -> Result<Operation, WireError> {
    Operation::parse(name).ok_or_else(|| format!("{name} missing from the ADM catalog").into())
}

fn verify_fixture(message: &Value, key: &Value) -> Result<(), WireError> {
    let key = URL_SAFE_NO_PAD.decode(key.as_str().ok_or("missing fixture verification key")?)?;
    let key = VerifyingKey::from_bytes(&key.try_into().map_err(|_| "invalid fixture key length")?)?;
    let signature = message["signature"]
        .as_str()
        .ok_or("missing fixture signature")?;
    verify_signature(message, signature, &key)
}

#[test]
fn adm_g17_catalog_accepts_signed_preview_and_execution_vectors() -> Result<(), WireError> {
    for (name, bytes) in [("node.enroll", ENROLL), ("node.remove", REMOVE)] {
        let vector = parse_json(bytes)?;
        let operation = operation(name)?;
        assert_eq!(operation.kind(), Kind::Command);
        assert_eq!(operation.minimum(), RiskClass::R4);
        assert_eq!(operation.permission(), "game.node.admin");
        assert_eq!(operation.phase(), 4);

        let evidence = &vector["preview_evidence"];
        assert_eq!(evidence["operation"], name);
        assert_eq!(evidence["operation_version"], 1);
        assert_eq!(evidence["params"], vector["preview_request"]["params"]);
        assert_eq!(evidence["target"], vector["preview_request"]["target"]);
        assert_eq!(evidence["target"], vector["execution_request"]["target"]);
        let preview_digest = digest(&vector["preview_evidence"])?;
        for (request_name, response_name, dry_run) in [
            ("preview_request", "preview_response", true),
            ("execution_request", "execution_response", false),
        ] {
            let request = &vector[request_name];
            let result = &vector[response_name];
            verify_fixture(request, &vector["request_public_key"])?;
            verify_fixture(result, &vector["result_public_key"])?;
            let request: Request = serde_json::from_value(request.clone())?;
            let response: Response = serde_json::from_value(result.clone())?;
            assert_eq!(request.operation, name);
            assert_eq!(request.operation_version, 1);
            assert!(!operation.supports_version(2));
            assert_eq!(request.dry_run, dry_run);
            operation.validate_target(&request.target)?;
            operation.validate_versioned_params(request.operation_version, &request.params)?;

            assert_eq!(response.request_id, request.request_id);
            assert_eq!(response.admin_operation_id, request.admin_operation_id);
            assert_eq!(response.status, Status::Succeeded);
            assert!(response.error.is_none());
            if dry_run {
                assert!(response.result.is_none());
                assert!(response.effective_revision.is_none());
                assert!(response.game_ledger_id.is_none());
                let preview = response.dry_run_preview.ok_or("missing preview")?;
                assert_eq!(preview.digest, preview_digest);
                assert_eq!(
                    serde_json::to_value(preview.effects)?,
                    vector["preview_evidence"]["effects"]
                );
            } else {
                assert!(response.dry_run_preview.is_none());
                assert!(response.effective_revision.is_some());
                assert!(response.game_ledger_id.is_some());
                assert_eq!(request.params["preview_digest"], preview_digest);
                assert_eq!(
                    request.params["expected_inventory_revision"],
                    evidence["params"]["expected_inventory_revision"]
                );
                let typed = response.result.ok_or("missing terminal result")?;
                assert_eq!(serde_json::to_value(typed)?, result["result"]);
                operation.validate_result(&result["result"])?;
            }
        }
        for key in ["request_id", "admin_operation_id", "nonce"] {
            assert_ne!(
                vector["preview_request"][key],
                vector["execution_request"][key]
            );
        }
    }
    Ok(())
}

#[test]
fn adm_g17_catalog_rejects_invalid_params_targets_and_result_members() -> Result<(), WireError> {
    for (name, bytes, other) in [
        ("node.enroll", ENROLL, REMOVE),
        ("node.remove", REMOVE, ENROLL),
    ] {
        let vector = parse_json(bytes)?;
        let operation = operation(name)?;
        let request: Request = serde_json::from_value(vector["execution_request"].clone())?;
        for (key, value) in [
            ("expected_inventory_revision", json!("a".repeat(63))),
            ("expected_inventory_revision", json!("A".repeat(64))),
            ("preview_digest", json!("a".repeat(43))),
            ("preview_digest", json!(42)),
            ("node_id", json!("node-moon")),
            ("world_id", json!("w-antica")),
            ("channel_id", json!("main")),
            ("certificate", json!("private-key")),
        ] {
            let mut params = request.params.clone();
            params[key] = value;
            assert!(
                operation.validate_params(&params).is_err(),
                "{name} accepted {key}"
            );
        }
        assert!(operation.validate_params(&json!({})).is_err());
        let mut preview_params = vector["preview_request"]["params"].clone();
        preview_params["preview_digest"] = Value::Null;
        operation.validate_params(&preview_params)?;
        for (key, value) in [
            ("node_id", Value::Null),
            ("node_id", json!("")),
            ("node_id", json!("node/other")),
            ("world_id", json!("w-antica")),
            ("character_id", json!("character")),
            ("account_ref", json!("account")),
        ] {
            let mut target = serde_json::to_value(&request.target)?;
            target[key] = value;
            assert!(
                operation
                    .validate_target(&serde_json::from_value(target)?)
                    .is_err(),
                "{name} accepted {key}"
            );
        }
        let other = parse_json(other)?;
        assert!(
            operation
                .validate_result(&other["execution_response"]["result"])
                .is_err()
        );
        let mut result = vector["execution_response"]["result"].clone();
        result["token"] = json!("secret");
        assert!(operation.validate_result(&result).is_err());
    }
    Ok(())
}
