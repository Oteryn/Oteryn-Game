use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-host-lifecycle/v1")
}
fn pretty<T: serde::Serialize>(v: &T) -> Result<String, WireError> {
    Ok(serde_json::to_string_pretty(v)? + "\n")
}
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
// Public, deterministic, TEST ONLY keys: never accepted by production inventory.
fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}
fn signed(mut v: Value, seed: u8) -> Result<Value, WireError> {
    v["signature"] = json!(sign(&v, &key(seed))?);
    Ok(v)
}
fn approval() -> Value {
    json!([{"admin_id":"admin-b","approval_id":"approval-test","approved_at":1699999999}])
}
fn fixture(verb: &str, args: Value) -> Result<Value, WireError> {
    let approvals = if matches!(verb, "stop" | "restart") {
        json!([])
    } else {
        approval()
    };
    signed(
        json!({
            "contract": HOST_CONTRACT, "command_id": format!("test-{verb}"),
            "host_id": "host-test", "node_id": "node-test", "environment": "production",
            "action": {"verb":verb,"arguments":args}, "delegation":null, "seq": 8,
            "not_before": 1700000000, "expires_at": 1700000120, "dry_run": false,
            "controls": {"requester":"admin-a", "reason":"test-only fixture",
                "step_up_at":1699999999,
                "approvals":approvals,
                "preview_digest":"a".repeat(64),"target_confirmation":"node-test"},
            "signer_key_id":"test-ops", "signature":""
        }),
        31,
    )
}
fn vectors() -> Result<BTreeMap<String, String>, WireError> {
    let h = "a".repeat(64);
    let release = signed(
        json!({"image_digest":h,"git_sha":"b".repeat(40),
        "package_digest":h,"rules_abi":"rules-v1","migration_scope":"expand-only",
        "rollback_safe":true,"signer_key_id":"test-release","signature":""}),
        32,
    )?;
    let verbs = [
        ("status", json!({})),
        ("start", json!({})),
        ("stop", json!({"drain_receipt":h})),
        ("restart", json!({"drain_receipt":h})),
        (
            "deploy",
            json!({"release":&release,"mode":"forward","drain_receipt":h}),
        ),
        (
            "apply-nodespec",
            json!({"nodespec_digest":h,"expected_revision":h}),
        ),
        (
            "provision-node",
            json!({"profile_id":"test-profile","nodespec_digest":h}),
        ),
        (
            "install-cert",
            json!({"certificate_digest":h,"spki_digest":h}),
        ),
        (
            "clear-reconciliation",
            json!({"reconciliation_id":"test-reconciliation","evidence_digest":h}),
        ),
    ];
    let mut out = BTreeMap::new();
    for (verb, args) in verbs {
        out.insert(
            format!("vectors/{verb}-valid.json"),
            pretty(&json!({
                "expected":"valid","now":1700000000,"last_seq":7,"envelope":fixture(verb,args)?
            }))?,
        );
    }
    for (name, mode, expected) in [
        ("rollback-stopped-valid", "rollback", "valid"),
        ("undrained-forward-invalid", "forward", "invalid-params"),
    ] {
        let args = json!({"release":release,"mode":mode,"drain_receipt":null});
        out.insert(
            format!("vectors/{name}.json"),
            pretty(&json!({
                "expected":expected,"now":1700000000,"last_seq":7,"envelope":fixture("deploy",args)?
            }))?,
        );
    }
    let base = fixture("stop", json!({"drain_receipt":h}))?;
    let approved = fixture(
        "provision-node",
        json!({"profile_id":"test-profile","nodespec_digest":h}),
    )?;
    for verb in ["stop", "restart"] {
        let mut e = fixture(verb, json!({"drain_receipt":h}))?;
        e["controls"]["approvals"] = approval();
        out.insert(
            format!("vectors/{verb}-with-approval-invalid.json"),
            pretty(&json!({
                "expected":"invalid-params","now":1700000000,"last_seq":7,"envelope":signed(e,31)?
            }))?,
        );
    }
    for (name, pointer, value, expected) in [
        ("expired", "/expires_at", json!(1700000000), "expired"),
        (
            "ttl-exceeded",
            "/expires_at",
            json!(1700000121),
            "ttl-exceeded",
        ),
        ("replayed-seq", "/seq", json!(7), "replay"),
        ("out-of-order-seq", "/seq", json!(9), "out-of-order"),
        (
            "admission-key",
            "/signer_key_id",
            json!("test-admission"),
            "signer-untrusted",
        ),
        (
            "unknown-verb",
            "/action/verb",
            json!("shell"),
            "invalid-params",
        ),
        ("extra-field", "/unexpected", json!(true), "invalid-params"),
        (
            "missing-second-approval",
            "/controls/approvals",
            json!([]),
            "control-missing",
        ),
        (
            "same-admin-twice",
            "/controls/approvals",
            json!([{"admin_id":"admin-a","approval_id":"one","approved_at":1699999999},{"admin_id":"admin-a","approval_id":"two","approved_at":1699999999}]),
            "control-missing",
        ),
        (
            "requester-as-approver",
            "/controls/approvals/0/admin_id",
            json!("admin-a"),
            "control-missing",
        ),
        (
            "admission-signature",
            "/signature",
            json!(""),
            "bad-signature",
        ),
        (
            "wrong-target",
            "/node_id",
            json!("other-node"),
            "wrong-target",
        ),
        (
            "preview-stale",
            "/controls/preview_digest",
            json!("b".repeat(64)),
            "preview-stale",
        ),
        (
            "missing-step-up",
            "/controls/step_up_at",
            Value::Null,
            "control-missing",
        ),
        ("zero-seq", "/seq", json!(0), "replay"),
    ] {
        // Stop and restart carry no approval, so another R4 verb shows its rules.
        let mut e = if pointer.starts_with("/controls/approvals") {
            approved.clone()
        } else {
            base.clone()
        };
        if pointer == "/unexpected" {
            e["unexpected"] = value;
        } else {
            *e.pointer_mut(pointer).ok_or("bad test pointer")? = value;
        }
        let now = if name == "expired" {
            e["not_before"] = json!(1699999999);
            1700000000
        } else {
            1700000000
        };
        let e = signed(
            e,
            if name == "admission-key" || name == "admission-signature" {
                33
            } else {
                31
            },
        )?;
        out.insert(
            format!("vectors/{name}-invalid.json"),
            pretty(&json!({
                "expected":expected,"now":now,"last_seq":7,"envelope":e
            }))?,
        );
    }
    let mut omitted = fixture("start", json!({}))?;
    omitted
        .as_object_mut()
        .ok_or("missing envelope")?
        .remove("delegation");
    out.insert(
        "vectors/omitted-null-delegation-invalid.json".into(),
        pretty(&json!({
            "expected":"bad-signature","now":1700000000,"last_seq":7,"envelope":omitted
        }))?,
    );
    out.insert(
        "vectors/signed-omitted-null-delegation-invalid.json".into(),
        pretty(&json!({
            "expected":"invalid-params","now":1700000000,"last_seq":7,"envelope":signed(omitted,31)?
        }))?,
    );
    out.extend(delegation_vectors()?);
    let receipts = receipt_vectors(&out)?;
    out.extend(receipts);
    let public = json!({"warning":"TEST ONLY; seeds are repeated bytes, not production keys",
        "ops_seed_byte":31,"release_seed_byte":32,"admission_seed_byte":33,"receipt_seed_byte":34,
        "ops_public_key":URL_SAFE_NO_PAD.encode(key(31).verifying_key().to_bytes()),
        "release_public_key":URL_SAFE_NO_PAD.encode(key(32).verifying_key().to_bytes()),
        "admission_public_key":URL_SAFE_NO_PAD.encode(key(33).verifying_key().to_bytes()),
        "receipt_public_key":URL_SAFE_NO_PAD.encode(key(34).verifying_key().to_bytes())});
    out.insert("vectors/test-keys.json".into(), pretty(&public)?);
    Ok(out)
}
/// Receipts of the published commands, signed with the test receipt key.
fn receipt_vectors(
    commands: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, WireError> {
    let receipt = |command: &str, members: Value, seed: u8| -> Result<Value, WireError> {
        let command: Value = serde_json::from_str(
            commands
                .get(&format!("vectors/{command}.json"))
                .ok_or("no command vector")?,
        )?;
        let command = &command["envelope"];
        let mut value = json!({
            "contract": HOST_CONTRACT, "command_id": command["command_id"],
            "host_id": command["host_id"], "node_id": command["node_id"],
            "seq": command["seq"], "request_digest": hash(&signed_bytes(command)?),
            "status": "rejected", "state": "unknown", "safe_point": "before-effect",
            "error": null, "audit_id": "test-audit", "impact": null,
            "recorded_at": 1700000001, "signer_key_id": "test-receipt", "signature": ""
        });
        for (name, member) in members.as_object().ok_or("members")? {
            value[name] = member.clone();
        }
        signed(value, seed)
    };
    let started = json!({"status":"succeeded","state":"running"});
    let mut started_with_seq = started.clone();
    started_with_seq["last_consumed_seq"] = json!(8);
    let mut out = BTreeMap::new();
    for (name, command, members, seed, expected) in [
        (
            "succeeded-valid",
            "start-valid",
            started.clone(),
            34,
            "valid",
        ),
        (
            "rejected-replay-valid",
            "replayed-seq-invalid",
            json!({"error":"replay","last_consumed_seq":7}),
            34,
            "valid",
        ),
        (
            "rejected-out-of-order-valid",
            "out-of-order-seq-invalid",
            json!({"error":"out-of-order","last_consumed_seq":7}),
            34,
            "valid",
        ),
        (
            "rejected-expired-valid",
            "expired-invalid",
            json!({"error":"expired","last_consumed_seq":7}),
            34,
            "valid",
        ),
        (
            "rejected-without-last-seq-invalid",
            "expired-invalid",
            json!({"error":"expired"}),
            34,
            "invalid-params",
        ),
        (
            "succeeded-with-last-seq-invalid",
            "start-valid",
            started_with_seq,
            34,
            "invalid-params",
        ),
        (
            "ops-key-invalid",
            "start-valid",
            started,
            31,
            "bad-signature",
        ),
    ] {
        out.insert(
            format!("vectors/receipt-{name}.json"),
            pretty(&json!({
                "expected":expected,"command_vector":format!("vectors/{command}.json"),
                "receipt":receipt(command,members,seed)?
            }))?,
        );
    }
    Ok(out)
}
fn verify_receipt(v: &Value) -> Result<(), HostError> {
    let raw = &v["receipt"];
    let signature = raw["signature"].as_str().ok_or(HostError::BadSignature)?;
    verify_signature(raw, signature, &key(34).verifying_key())
        .map_err(|_| HostError::BadSignature)?;
    let receipt: HostReceipt =
        serde_json::from_value(raw.clone()).map_err(|_| HostError::InvalidParams)?;
    if serde_json::to_value(&receipt).map_err(|_| HostError::InvalidParams)? != *raw {
        return Err(HostError::InvalidParams);
    }
    receipt.check_rejection()
}
fn delegation_binding() -> Value {
    json!({"delegation_id":"delegation-test", "operation":"world-restart", "approved_verb":"restart",
        "admin_operation_id":"adm01-operation-test", "request_digest":"b".repeat(64),
        "approval_id":"adm01-approval-test", "world_id":"world-test", "node_id":"node-test"})
}
fn delegation_vectors() -> Result<BTreeMap<String, String>, WireError> {
    let mut e = fixture("restart", json!({"drain_receipt":"a".repeat(64)}))?;
    e["delegation"] = delegation_binding();
    let base = json!({"expected":"valid", "now":1700000000,"last_seq":7,
        "envelope":signed(e,31)?,"assigned_world_id":"world-test",
        "delegation_authorization":{"binding":delegation_binding(),"expires_at":1700000060,"consumed":false}});
    let mut out = BTreeMap::new();
    out.insert("vectors/delegation-valid.json".into(), pretty(&base)?);
    for (name, pointer, value, expected) in [
        (
            "wrong-node-for-world",
            "/assigned_world_id",
            json!("different-world"),
            "delegation-target-mismatch",
        ),
        (
            "wrong-world",
            "/envelope/delegation/world_id",
            json!("different-world"),
            "delegation-target-mismatch",
        ),
        (
            "missing-delegation",
            "/envelope/delegation",
            Value::Null,
            "delegation-missing",
        ),
        (
            "missing-delegation-approval",
            "/delegation_authorization",
            Value::Null,
            "delegation-missing",
        ),
        (
            "expired-delegation",
            "/delegation_authorization/expires_at",
            json!(1700000000),
            "delegation-expired",
        ),
        (
            "consumed-delegation",
            "/delegation_authorization/consumed",
            json!(true),
            "delegation-consumed",
        ),
        (
            "wrong-parent-request",
            "/envelope/delegation/request_digest",
            json!("c".repeat(64)),
            "delegation-target-mismatch",
        ),
        (
            "wrong-parent-operation",
            "/envelope/delegation/admin_operation_id",
            json!("other-operation"),
            "delegation-target-mismatch",
        ),
        (
            "wrong-delegated-node",
            "/envelope/delegation/node_id",
            json!("other-node"),
            "delegation-target-mismatch",
        ),
    ] {
        let mut v = base.clone();
        *v.pointer_mut(pointer).ok_or("bad delegation pointer")? = value;
        v["envelope"] = signed(v["envelope"].clone(), 31)?;
        v["expected"] = json!(expected);
        out.insert(format!("vectors/{name}-invalid.json"), pretty(&v)?);
    }
    let mut wrong_verb = base.clone();
    wrong_verb["envelope"]["action"]["verb"] = json!("stop");
    wrong_verb["envelope"] = signed(wrong_verb["envelope"].clone(), 31)?;
    wrong_verb["expected"] = json!("delegation-verb-mismatch");
    out.insert(
        "vectors/delegation-verb-mismatch-invalid.json".into(),
        pretty(&wrong_verb)?,
    );
    let mut start = base.clone();
    start["envelope"]["delegation"]["approved_verb"] = json!("start");
    start["delegation_authorization"]["binding"]["approved_verb"] = json!("start");
    start["envelope"]["action"] = json!({"verb":"start", "arguments":{}});
    start["envelope"]["controls"]["approvals"] = approval();
    start["envelope"] = signed(start["envelope"].clone(), 31)?;
    out.insert(
        "vectors/delegation-start-valid.json".into(),
        pretty(&start)?,
    );
    for (name, field, value, expected) in [
        ("step-up", "step_up_at", Value::Null, "control-missing"),
        ("approver", "approvals", json!([]), "control-missing"),
        (
            "distinct-approver",
            "approvals",
            json!([{"admin_id":"admin-a","approval_id":"approval-test","approved_at":1699999999}]),
            "control-missing",
        ),
        ("preview", "preview_digest", Value::Null, "preview-stale"),
        (
            "confirmation",
            "target_confirmation",
            Value::Null,
            "control-missing",
        ),
    ] {
        let mut v = start.clone();
        v["envelope"]["controls"][field] = value;
        v["envelope"] = signed(v["envelope"].clone(), 31)?;
        v["expected"] = json!(expected);
        out.insert(
            format!("vectors/delegation-start-missing-{name}-invalid.json"),
            pretty(&v)?,
        );
    }
    let mut changed_binding = base.clone();
    changed_binding["envelope"]["delegation"]["approved_verb"] = json!("stop");
    changed_binding["envelope"] = signed(changed_binding["envelope"].clone(), 31)?;
    changed_binding["expected"] = json!("delegation-verb-mismatch");
    out.insert(
        "vectors/delegation-changed-approved-verb-invalid.json".into(),
        pretty(&changed_binding)?,
    );
    // node.drain uses the same world/node binding, rather than a second authority path.
    let mut drain = base.clone();
    drain["envelope"]["delegation"]["operation"] = json!("node-drain");
    drain["delegation_authorization"]["binding"]["operation"] = json!("node-drain");
    drain["envelope"] = signed(drain["envelope"].clone(), 31)?;
    out.insert(
        "vectors/delegation-node-drain-valid.json".into(),
        pretty(&drain)?,
    );
    Ok(out)
}

#[test]
fn delegated_transitions_require_live_approval_and_world_ownership() -> Result<(), WireError> {
    let mut mismatches = Vec::new();
    for (name, bytes) in delegation_vectors()? {
        let v: Value = serde_json::from_str(&bytes)?;
        let actual = match verify(&v) {
            Ok(()) => json!("valid"),
            Err(e) => serde_json::to_value(e)?,
        };
        if actual != v["expected"] {
            mismatches.push((name, v["expected"].clone(), actual));
        }
    }
    assert_eq!(mismatches, Vec::new(), "delegation conformance failures");
    Ok(())
}
#[test]
fn delegated_start_requires_every_r4_control() -> Result<(), WireError> {
    let mut direct = json!({"envelope":fixture("start", json!({}))?,"now":1700000000,"last_seq":7});
    direct["envelope"]["controls"]["step_up_at"] = Value::Null;
    direct["envelope"]["controls"]["approvals"] = json!([]);
    direct["envelope"]["controls"]["preview_digest"] = Value::Null;
    direct["envelope"]["controls"]["target_confirmation"] = Value::Null;
    direct["envelope"] = signed(direct["envelope"].clone(), 31)?;
    assert_eq!(
        verify(&direct),
        Ok(()),
        "independently authorized direct start remains R2"
    );
    for (name, bytes) in delegation_vectors()? {
        if name.contains("delegation-start-") {
            let v: Value = serde_json::from_str(&bytes)?;
            let actual = match verify(&v) {
                Ok(()) => json!("valid"),
                Err(e) => serde_json::to_value(e)?,
            };
            assert_eq!(actual, v["expected"], "{name}");
        }
    }
    Ok(())
}
#[test]
fn restart_delegation_cannot_authorize_stop() -> Result<(), WireError> {
    let all = delegation_vectors()?;
    let v: Value = serde_json::from_str(
        all.get("vectors/delegation-verb-mismatch-invalid.json")
            .ok_or("missing verb vector")?,
    )?;
    let actual = match verify(&v) {
        Ok(()) => json!("valid"),
        Err(e) => serde_json::to_value(e)?,
    };
    assert_eq!(actual, json!("delegation-verb-mismatch"));
    Ok(())
}
fn verify(v: &Value) -> Result<(), HostError> {
    // Authenticate the original parsed wire object before any typed normalization.
    let raw = &v["envelope"];
    if raw["signer_key_id"] != "test-ops" {
        return Err(HostError::SignerUntrusted);
    }
    let signature = raw["signature"].as_str().ok_or(HostError::BadSignature)?;
    verify_signature(raw, signature, &key(31).verifying_key())
        .map_err(|_| HostError::BadSignature)?;
    let e: HostEnvelope =
        serde_json::from_value(raw.clone()).map_err(|_| HostError::InvalidParams)?;
    if serde_json::to_value(&e).map_err(|_| HostError::InvalidParams)? != *raw {
        return Err(HostError::InvalidParams);
    }
    let id = |s: &str| HostId::try_from(s.to_owned());
    let host = id("host-test").map_err(|_| HostError::InvalidParams)?;
    let node = id("node-test").map_err(|_| HostError::InvalidParams)?;
    let ops = id("test-ops").map_err(|_| HostError::InvalidParams)?;
    let release = id("test-release").map_err(|_| HostError::InvalidParams)?;
    let preview = HostHash::try_from("a".repeat(64)).map_err(|_| HostError::InvalidParams)?;
    let binding: Option<HostDelegation> = v["delegation_authorization"]
        .get("binding")
        .map(|b| serde_json::from_value(b.clone()))
        .transpose()
        .map_err(|_| HostError::InvalidParams)?;
    let assigned_world: Option<HostId> = v
        .get("assigned_world_id")
        .map(|w| serde_json::from_value(w.clone()))
        .transpose()
        .map_err(|_| HostError::InvalidParams)?;
    let authorization = binding
        .as_ref()
        .map(|binding| -> Result<_, HostError> {
            Ok(HostDelegationAuthorization {
                binding,
                expires_at: v["delegation_authorization"]["expires_at"]
                    .as_u64()
                    .ok_or(HostError::InvalidParams)?,
                consumed: v["delegation_authorization"]["consumed"]
                    .as_bool()
                    .ok_or(HostError::InvalidParams)?,
            })
        })
        .transpose()?;
    verify_host_command(
        &e,
        &HostVerification {
            now: v["now"].as_u64().ok_or(HostError::InvalidParams)?,
            last_seq: v["last_seq"].as_u64().ok_or(HostError::InvalidParams)?,
            host_id: &host,
            node_id: &node,
            environment: HostEnvironment::Production,
            ops_key_id: &ops,
            ops_key: &key(31).verifying_key(),
            release_key_id: &release,
            release_key: &key(32).verifying_key(),
            preview_digest: Some(&preview),
            delegation: authorization,
            assigned_world_id: assigned_world.as_ref(),
        },
    )
}
fn files(dir: &Path, base: &Path, out: &mut BTreeMap<String, String>) -> Result<(), WireError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        assert!(!entry.file_type()?.is_symlink());
        if entry.file_type()?.is_dir() {
            files(&entry.path(), base, out)?;
        } else if entry.path() != base.join("LOCK.md") {
            out.insert(
                entry
                    .path()
                    .strip_prefix(base)?
                    .to_string_lossy()
                    .into_owned(),
                hash(&fs::read(entry.path())?),
            );
        }
    }
    Ok(())
}
#[test]
fn host_schemas_exist() -> Result<(), WireError> {
    assert_eq!(host_lifecycle_schemas()?.len(), 5);
    Ok(())
}
#[test]
fn nullable_fields_are_required_in_every_host_schema() -> Result<(), WireError> {
    let nullable_fields: &[(&str, &[&str])] = &[
        ("HostEnvelope", &["delegation"]),
        ("HostDeploy", &["drain_receipt"]),
        (
            "HostControls",
            &["step_up_at", "preview_digest", "target_confirmation"],
        ),
        ("HostReceipt", &["error", "impact"]),
        ("HostImpact", &["delegation", "affected_world_id"]),
        ("HostAuditRecord", &["delegation", "error"]),
    ];
    for (name, text) in host_lifecycle_schemas()? {
        let schema: Value = serde_json::from_str(&text)?;
        for (ty, fields) in nullable_fields {
            let definition = if schema["title"] == *ty {
                &schema
            } else if let Some(definition) = schema["$defs"].get(*ty) {
                definition
            } else {
                continue;
            };
            let required = definition["required"]
                .as_array()
                .ok_or("missing required")?;
            for field in *fields {
                assert!(required.contains(&json!(field)), "{name}: {ty}.{field}");
                let variants = definition["properties"][*field]["anyOf"]
                    .as_array()
                    .ok_or("missing nullable variants")?;
                assert!(
                    variants.iter().any(|variant| variant["type"] == "null"),
                    "{name}: {ty}.{field} must remain nullable"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn command_schema_rejects_omitted_null_delegation() -> Result<(), WireError> {
    // These checks run even without the optional Python validator.
    let schemas = host_lifecycle_schemas()?;
    let schema: Value =
        serde_json::from_str(schemas.get("command.schema.json").ok_or("missing schema")?)?;
    assert!(
        schema["required"]
            .as_array()
            .ok_or("missing required")?
            .contains(&json!("delegation"))
    );
    let all = vectors()?;
    let mut v: Value = serde_json::from_str(
        all.get("vectors/signed-omitted-null-delegation-invalid.json")
            .ok_or("missing vector")?,
    )?;
    assert_eq!(verify(&v), Err(HostError::InvalidParams));
    v["envelope"]["delegation"] = Value::Null;
    v["envelope"] = signed(v["envelope"].clone(), 31)?;
    assert_eq!(verify(&v), Ok(()));
    let status = std::process::Command::new("python3")
        .args([
            "-c",
            r#"
import json, pathlib, sys
try:
    from jsonschema import Draft202012Validator
except ModuleNotFoundError as e:
    if e.name != 'jsonschema':
        raise
    print('SKIP: optional Python jsonschema unavailable; Rust required/null and roundtrip checks remain active')
    sys.exit(0)
root = pathlib.Path(sys.argv[1])
schema = json.loads((root / 'command.schema.json').read_text())
vector = json.loads((root / 'vectors/signed-omitted-null-delegation-invalid.json').read_text())
validator = Draft202012Validator(schema)
Draft202012Validator.check_schema(schema)
envelope = vector['envelope']
assert 'delegation' not in envelope
errors = list(validator.iter_errors(envelope))
assert any(e.validator == 'required' and "'delegation'" in e.message for e in errors), errors
envelope['delegation'] = None
validator.validate(envelope)
"#,
        ])
        .arg(root())
        .status()?;
    assert!(
        status.success(),
        "command schema validation failed: {status}"
    );
    Ok(())
}

#[test]
fn schemas_vectors_and_lock_regenerate_byte_identically() -> Result<(), WireError> {
    let root = root();
    let update = std::env::var_os("UPDATE_HOST_GOLDENS").is_some();
    let mut generated = host_lifecycle_schemas()?;
    generated.extend(vectors()?);
    for (name, expected) in &generated {
        let path = root.join(name);
        if update {
            fs::create_dir_all(path.parent().ok_or("no parent")?)?;
            fs::write(&path, expected)?;
        }
        assert_eq!(fs::read_to_string(path)?, *expected, "{name}");
    }
    let mut actual = BTreeMap::new();
    files(&root, &root, &mut actual)?;
    assert_eq!(
        actual.len(),
        generated.len() + 1,
        "only README plus generated files allowed"
    );
    assert!(actual.contains_key("README.md"));
    let mut lock = String::from(
        "# SHA-256 lock\n\nGenerated by `UPDATE_HOST_GOLDENS=1 cargo test -p oteryn-admin-contracts --test host_lifecycle`.\n\n| File | SHA-256 |\n|---|---|\n",
    );
    for (name, digest) in actual {
        lock.push_str(&format!("| `{name}` | `{digest}` |\n"));
    }
    if update {
        fs::write(root.join("LOCK.md"), &lock)?;
    }
    assert_eq!(fs::read_to_string(root.join("LOCK.md"))?, lock);
    Ok(())
}
#[test]
fn signed_vectors_verify_or_reject_as_declared() -> Result<(), WireError> {
    for name in vectors()?
        .keys()
        .filter(|name| !name.ends_with("test-keys.json"))
    {
        let v = parse_json(&fs::read(root().join(name))?)?;
        let outcome = if v.get("receipt").is_some() {
            verify_receipt(&v)
        } else {
            verify(&v)
        };
        let actual = match outcome {
            Ok(()) => json!("valid"),
            Err(e) => serde_json::to_value(e)?,
        };
        assert_eq!(actual, v["expected"], "{name}");
    }
    Ok(())
}
#[test]
fn a_rejection_must_agree_with_its_own_sequence_and_error() -> Result<(), WireError> {
    let all = vectors()?;
    let text = all
        .get("vectors/receipt-rejected-out-of-order-valid.json")
        .ok_or("no vector")?;
    let base: Value = serde_json::from_str(text)?;
    for (member, value) in [
        ("last_consumed_seq", json!(8)),
        ("last_consumed_seq", Value::Null),
        ("error", Value::Null),
        ("error", json!("replay")),
        ("error", json!("busy")),
        ("state", json!("stopped")),
        ("safe_point", json!("after-save")),
        ("status", json!("failed")),
    ] {
        let mut v = base.clone();
        v["receipt"][member] = value.clone();
        v["receipt"] = signed(v["receipt"].clone(), 34)?;
        assert_eq!(
            verify_receipt(&v),
            Err(HostError::InvalidParams),
            "{member}: {value}"
        );
    }
    Ok(())
}
#[test]
fn release_binding_and_ops_signature_reject_tampering() -> Result<(), WireError> {
    let all = vectors()?;
    let mut deploy: Value =
        serde_json::from_str(all.get("vectors/deploy-valid.json").ok_or("no deploy")?)?;
    for field in [
        "image_digest",
        "git_sha",
        "package_digest",
        "rules_abi",
        "migration_scope",
        "rollback_safe",
    ] {
        let mut v = deploy.clone();
        v["envelope"]["action"]["arguments"]["release"][field] = match field {
            "git_sha" => json!("c".repeat(40)),
            "rules_abi" => json!("rules-v2"),
            "migration_scope" => json!("maintenance"),
            "rollback_safe" => json!(false),
            _ => json!("c".repeat(64)),
        };
        v["envelope"] = signed(v["envelope"].clone(), 31)?;
        assert_eq!(verify(&v), Err(HostError::ReleaseUntrusted), "{field}");
    }
    deploy["envelope"]["action"]["arguments"]["mode"] = json!("rollback");
    deploy["envelope"]["action"]["arguments"]["release"]["rollback_safe"] = json!(false);
    deploy["envelope"]["action"]["arguments"]["release"] = signed(
        deploy["envelope"]["action"]["arguments"]["release"].clone(),
        32,
    )?;
    deploy["envelope"] = signed(deploy["envelope"].clone(), 31)?;
    assert_eq!(verify(&deploy), Err(HostError::UnsafeRollback));
    deploy["envelope"]["seq"] = json!(9);
    assert_eq!(verify(&deploy), Err(HostError::BadSignature));
    Ok(())
}
#[test]
fn strict_wire_bounds_unknown_fields_and_ttl_edges() -> Result<(), WireError> {
    let base = fixture("start", json!({}))?;
    for pointer in ["/controls", "/action/arguments"] {
        let mut v = base.clone();
        v.pointer_mut(pointer).ok_or("pointer")?["extra"] = json!(true);
        assert!(serde_json::from_value::<HostEnvelope>(v).is_err());
    }
    assert!(HostId::try_from("../escape".to_owned()).is_err());
    assert!(HostId::try_from("x".repeat(129)).is_err());
    assert!(HostNumber::try_from(9_007_199_254_740_992).is_err());
    assert!(parse_json(br#"{"seq":1,"seq":2}"#).is_err());
    let mut v = json!({"envelope":base,"now":1700000000,"last_seq":7});
    assert_eq!(verify(&v), Ok(()));
    v["now"] = json!(1699999999);
    assert_eq!(verify(&v), Err(HostError::Expired));
    v["now"] = json!(1700000120);
    assert_eq!(verify(&v), Err(HostError::Expired));
    Ok(())
}

#[test]
fn every_verb_enforces_its_policy_floor() -> Result<(), WireError> {
    let all = vectors()?;
    for (verb, risk) in [
        ("status", HostRisk::R2),
        ("start", HostRisk::R2),
        ("stop", HostRisk::R4),
        ("restart", HostRisk::R4),
        ("deploy", HostRisk::R4),
        ("apply-nodespec", HostRisk::R3),
        ("provision-node", HostRisk::R4),
        ("install-cert", HostRisk::R3),
        ("clear-reconciliation", HostRisk::R4),
    ] {
        let sample = all
            .get(&format!("vectors/{verb}-valid.json"))
            .ok_or("missing verb")?;
        let mut v: Value = serde_json::from_str(sample)?;
        let envelope: HostEnvelope = serde_json::from_value(v["envelope"].clone())?;
        assert_eq!(
            envelope.action.risk(HostEnvironment::Production),
            risk,
            "{verb}"
        );
        assert_eq!(
            envelope.action.risk(HostEnvironment::Test),
            if verb == "deploy" { HostRisk::R3 } else { risk },
            "{verb}"
        );
        v["envelope"]["controls"]["approvals"] = json!([]);
        v["envelope"] = signed(v["envelope"].clone(), 31)?;
        assert_eq!(
            verify(&v),
            if risk == HostRisk::R4 && !matches!(verb, "stop" | "restart") {
                Err(HostError::ControlMissing)
            } else {
                Ok(())
            },
            "{verb}"
        );
        v["envelope"]["dry_run"] = json!(true);
        v["envelope"] = signed(v["envelope"].clone(), 31)?;
        assert_eq!(verify(&v), Ok(()), "{verb} preview before approval");
        v["envelope"]["controls"]["step_up_at"] = Value::Null;
        v["envelope"] = signed(v["envelope"].clone(), 31)?;
        assert_eq!(
            verify(&v),
            if risk == HostRisk::R2 {
                Ok(())
            } else {
                Err(HostError::ControlMissing)
            },
            "{verb}"
        );
    }
    Ok(())
}

#[test]
fn original_envelope_signature_and_typed_roundtrip_are_required() -> Result<(), WireError> {
    for field in [
        "delegation",
        "step_up_at",
        "preview_digest",
        "target_confirmation",
    ] {
        let mut e = fixture("start", json!({}))?;
        let pointer = if field == "delegation" {
            String::new()
        } else {
            "/controls".to_owned()
        };
        e.pointer_mut(&pointer).ok_or("missing object")?[field] = Value::Null;
        e = signed(e, 31)?;
        e.pointer_mut(&pointer)
            .and_then(Value::as_object_mut)
            .ok_or("missing object")?
            .remove(field);
        let mut v = json!({"envelope":e,"now":1700000000,"last_seq":7});
        assert_eq!(
            verify(&v),
            Err(HostError::BadSignature),
            "unsigned removal: {field}"
        );
        v["envelope"] = signed(v["envelope"].clone(), 31)?;
        assert_eq!(
            verify(&v),
            Err(HostError::InvalidParams),
            "signed non-roundtrip: {field}"
        );
    }
    Ok(())
}

#[test]
fn one_approval_from_requester_is_rejected_independently_of_count() -> Result<(), WireError> {
    let all = vectors()?;
    let bytes = all
        .get("vectors/requester-as-approver-invalid.json")
        .ok_or("missing one-approval identity vector")?;
    let v: Value = serde_json::from_str(bytes)?;
    assert_eq!(
        v["envelope"]["controls"]["approvals"]
            .as_array()
            .ok_or("missing approvals")?
            .len(),
        1
    );
    assert_eq!(verify(&v), Err(HostError::ControlMissing));
    let mut distinct = v.clone();
    distinct["envelope"]["controls"]["approvals"][0]["admin_id"] = json!("admin-b");
    distinct["envelope"] = signed(distinct["envelope"].clone(), 31)?;
    assert_eq!(verify(&distinct), Ok(()));
    Ok(())
}

#[test]
fn one_admin_stops_or_restarts_and_an_approval_is_refused() -> Result<(), WireError> {
    let all = vectors()?;
    for verb in ["stop", "restart"] {
        let bytes = all
            .get(&format!("vectors/{verb}-valid.json"))
            .ok_or("missing verb")?;
        let alone: Value = serde_json::from_str(bytes)?;
        assert_eq!(alone["envelope"]["controls"]["approvals"], json!([]));
        assert_eq!(verify(&alone), Ok(()), "{verb}");
        for dry_run in [false, true] {
            let mut v = alone.clone();
            v["envelope"]["dry_run"] = json!(dry_run);
            v["envelope"]["controls"]["approvals"] = approval();
            v["envelope"] = signed(v["envelope"].clone(), 31)?;
            assert_eq!(verify(&v), Err(HostError::InvalidParams), "{verb}");
        }
        // The remaining R4 controls are all still required.
        for (field, value, error) in [
            ("step_up_at", json!(1699999699), HostError::ControlMissing),
            (
                "target_confirmation",
                json!("other-node"),
                HostError::ControlMissing,
            ),
            ("preview_digest", Value::Null, HostError::PreviewStale),
        ] {
            let mut v = alone.clone();
            v["envelope"]["controls"][field] = value;
            v["envelope"] = signed(v["envelope"].clone(), 31)?;
            assert_eq!(verify(&v), Err(error), "{verb} {field}");
        }
    }
    Ok(())
}

#[test]
fn schema_and_rust_text_bounds_reject_trailing_newlines() -> Result<(), WireError> {
    // Python's standard-library re.search exercises the emitted pattern keyword,
    // including the final-newline behavior shared with JSON Schema regex semantics.
    // No third-party validator dependency is needed for these ASCII patterns.
    let schemas = host_lifecycle_schemas()?;
    let mut child = std::process::Command::new("python3")
        .args(["-c", r#"
import json, re, sys
schemas = json.load(sys.stdin)
valid = {'HostId':'admin-a', 'HostReason':'reason', 'HostHash':'a'*64,
         'HostGitSha':'b'*40, 'HostSignature':'c'*86}
failures = []
seen = set()
for name, text in schemas.items():
    for ty, schema in json.loads(text).get('$defs', {}).items():
        if ty not in valid:
            continue
        seen.add(ty)
        def accepts(value):
            return (schema.get('minLength', 0) <= len(value) <= schema.get('maxLength', len(value))
                    and re.search(schema['pattern'], value) is not None)
        assert accepts(valid[ty]), (name, ty, 'valid rejected')
        for ending in ['\n', '\r', '\r\n', '\u2028', '\u2029']:
            if accepts(valid[ty] + ending) or re.search(schema['pattern'], valid[ty] + ending) is not None:
                failures.append((name, ty, repr(ending)))
assert seen == set(valid), seen
assert not failures, failures
"#])
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    use std::io::Write;
    child
        .stdin
        .take()
        .ok_or("missing stdin")?
        .write_all(&serde_json::to_vec(&schemas)?)?;
    let status = child.wait()?;
    assert!(status.success(), "schema text validation failed: {status}");
    assert!(serde_json::from_value::<HostId>(json!("admin-a\n")).is_err());
    assert!(serde_json::from_value::<HostReason>(json!("reason\n")).is_err());
    Ok(())
}
