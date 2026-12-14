use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    CONTRACT, ErrorCode, Kind, Request, RiskClass, WireError, digest, parse_json, verify_signature,
};
use serde_json::Value;
use std::{fs, path::Path};

fn vectors() -> Result<Value, WireError> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/contracts/admin-control/v1/fixtures/adm-g11");
    Ok(parse_json(&fs::read(
        dir.join("world.content.activate.v1.vectors.json"),
    )?)?)
}

fn key(value: &Value) -> Result<VerifyingKey, WireError> {
    let encoded = value.as_str().ok_or("missing fixture key")?;
    let bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(encoded)?
        .try_into()
        .map_err(|_| "wrong public key length")?;
    Ok(VerifyingKey::from_bytes(&bytes)?)
}

#[test]
fn content_activation_vectors_use_adm_v1_signatures() -> Result<(), WireError> {
    let vectors = vectors()?;
    let requests = vectors["requests"].as_object().ok_or("missing requests")?;
    let responses = vectors["responses"]
        .as_object()
        .ok_or("missing responses")?;
    let signer = key(&vectors["platform_public_key"])?;
    let result_signer = key(&vectors["agent_public_key"])?;

    for envelope in requests.values() {
        let request: Request = serde_json::from_value(envelope.clone())?;
        assert_eq!(serde_json::to_value(&request)?, *envelope);
        assert_eq!(request.contract, CONTRACT);
        assert_eq!(request.operation, "world.content.activate");
        assert_eq!(request.operation_version, 1);
        assert_eq!(request.kind, Kind::Command);
        assert_eq!(request.risk_class, RiskClass::R3);
        verify_signature(&request, &request.signature, &signer)?;
    }
    for response in responses.values() {
        let signature = response["signature"]
            .as_str()
            .ok_or("missing response signature")?;
        verify_signature(response, signature, &result_signer)?;
        if let Some(error) = response["error"].as_object() {
            let code: ErrorCode = serde_json::from_value(error["code"].clone())?;
            assert_eq!(error["retryable"], code.retryable());
        }
    }
    Ok(())
}

#[test]
fn content_activation_preview_binds_intent_and_current_facts() -> Result<(), WireError> {
    let vectors = vectors()?;
    let mut input = vectors["preview_digest_input"].clone();
    let preview = &vectors["responses"]["preview"];
    let request = &vectors["requests"]["preview"];
    let execute = &vectors["requests"]["execute"];
    let visible_digest = &preview["dry_run_preview"]["digest"];

    assert!(request["dry_run"].as_bool().ok_or("missing dry-run flag")?);
    assert!(preview["result"].is_null());
    assert_eq!(input["params"], request["params"]);
    assert_eq!(input["world_id"], request["target"]["world_id"]);
    assert_eq!(input["effects"], preview["dry_run_preview"]["effects"]);
    assert_eq!(*visible_digest, digest(&input)?);
    assert_eq!(*visible_digest, execute["params"]["preview_digest"]);
    assert_ne!(request["admin_operation_id"], execute["admin_operation_id"]);

    input["facts"]["topology_revision"] = vectors["stale_topology_revision"].clone();
    assert_ne!(*visible_digest, digest(&input)?);
    Ok(())
}

#[test]
fn content_activation_wire_outcomes_preserve_binding_and_closed_refusals() -> Result<(), WireError>
{
    let vectors = vectors()?;
    let requests = &vectors["requests"];
    let responses = &vectors["responses"];
    for (name, code) in [
        ("scope_denied", "ADM_FORBIDDEN"),
        ("bad_input", "ADM_INVALID_PARAMS"),
        ("conflicting_reuse", "ADM_IDEMPOTENCY_CONFLICT"),
        ("expired", "ADM_EXPIRED"),
        ("stale_preview", "ADM_PREVIEW_STALE"),
        ("captured_envelope", "ADM_REPLAY"),
    ] {
        let response = &responses[name];
        assert_eq!(response["error"]["code"], code);
        assert_eq!(response["error"]["retryable"], false);
        assert_eq!(
            response["status"],
            if name == "expired" {
                "expired"
            } else {
                "rejected"
            }
        );
        for field in ["result", "effective_revision", "dry_run_preview"] {
            assert_eq!(response.get(field), Some(&Value::Null), "{name}.{field}");
        }
    }

    let execute = &requests["execute"];
    let conflict = &requests["conflicting_reuse"];
    assert_eq!(
        execute["admin_operation_id"],
        conflict["admin_operation_id"]
    );
    assert_ne!(execute["request_id"], conflict["request_id"]);
    assert_ne!(
        execute["params"]["activation_sequence"],
        conflict["params"]["activation_sequence"]
    );

    for (request, response) in [
        (execute, &responses["committed"]),
        (&requests["first_issuance"], &responses["first_issuance"]),
    ] {
        assert_eq!(request["request_id"], response["request_id"]);
        assert_eq!(
            request["admin_operation_id"],
            response["admin_operation_id"]
        );
        let mut intent = request["params"]
            .as_object()
            .ok_or("missing params")?
            .clone();
        intent.remove("preview_digest");
        let mut body = response["result"]
            .as_object()
            .ok_or("missing result")?
            .clone();
        assert_eq!(body.remove("activation"), Some(Value::from("next_boot")));
        assert_eq!(body, intent);
        assert_eq!(response["effective_revision"], body["activation_sequence"]);
    }
    Ok(())
}
