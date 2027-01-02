use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{
    CONTRACT, Operation, OperationResult, Request, Response, WireError, sign, verify_signature,
};
use serde_json::{Value, json};
use std::path::Path;

const OP: Operation = Operation::IncidentEvidenceActivityList;
const WORLD: &str = "019a5620-0000-7000-8000-000000000011";
const REQUEST: &str = "019a5620-0000-7000-8000-000000000101";
const EPOCH: &str = "019a5620-0000-4000-8000-000000000111";
const SESSION: &str = "019a5620-0000-7000-8000-000000000121";
const STREAM: &str = "019a5620-0000-7000-8000-000000000131";

fn event(revision: u8, transition: &Value, source: Option<&str>) -> Value {
    let family = if transition.get("sanction_kind").is_some() {
        "sanction_transition"
    } else {
        "session_transition"
    };
    let mut event = json!({
        "event_id": format!("019a5620-0000-8000-8000-0000000002{revision:02x}"),
        "event_type": family, "transition": transition,
        "occurred_at": format!("2098-12-31T10:00:{revision:02}.000000Z"),
        "redaction": if source.is_some() { "revealed" } else { "masked" },
        "evidence_epoch": EPOCH, "source_revision": revision.to_string()
    });
    if let Some(source) = source {
        event["restricted"] = json!({"source_event_ref": source, "evidence_ref": format!("{revision:02x}").repeat(32)});
    }
    event
}

fn fixture() -> Result<Value, WireError> {
    let key = SigningKey::from_bytes(&[10; 32]);
    let mut request: Request = serde_json::from_value(json!({
        "contract": CONTRACT, "operation": OP.name(), "operation_version": 1, "kind": "query",
        "request_id": REQUEST, "admin_operation_id": REQUEST,
        "target": {"world_id": WORLD, "node_id": null, "character_id": null, "account_ref": null},
        "params": {
            "case_id": "019a5620-0000-7000-8000-000000000081", "world_id": WORLD,
            "subject_type": "character", "subject_id": "019a5620-0000-7000-8000-000000000031",
            "event_families": ["session_transition", "sanction_transition"],
            "from": "2098-12-31T09:00:00Z", "through": "2098-12-31T12:00:00Z", "page_size": 50,
            "cursor": null, "retention_scope_ref": "019a5620-0000-7000-8000-000000000082",
            "include_restricted": false
        },
        "dry_run": false,
        "actor": {
            "admin_id": "gpo-investigator", "roles": ["game_investigator"],
            "permission": OP.permission(), "mfa_at": "2099-01-01T00:00:05Z", "step_up_at": null,
            "ip_hash": "fixture-operator", "session_ref": "fixture-session"
        },
        "reason": null, "approvals": [], "risk_class": "R1",
        "issued_at": "2099-01-01T00:00:05Z", "expires_at": "2099-01-01T00:01:05Z",
        "nonce": "CgoKCgoKCgoKCgoKCgoKCg", "signer_key_id": "gpo-10-fixture-key", "signature": ""
    }))?;
    request.signature = sign(&request, &key)?;

    let transitions = [
        (
            json!({"kind": "STARTED", "session_generation": "7"}),
            SESSION,
        ),
        (
            json!({"kind": "APPLIED", "sanction_kind": "ban_character"}),
            STREAM,
        ),
        (json!({"kind": "ENDED"}), SESSION),
        (
            json!({"kind": "EXPIRED", "sanction_kind": "ban_character"}),
            STREAM,
        ),
        (
            json!({"kind": "REVOKED", "sanction_kind": "ban_character"}),
            STREAM,
        ),
    ];
    let mut responses = serde_json::Map::new();
    for (name, take, revealed) in [
        ("succeeded-masked", 5, false),
        ("succeeded-restricted", 5, true),
        ("succeeded-empty", 0, false),
    ] {
        let events: Vec<_> = (1..=take)
            .zip(&transitions)
            .map(|(revision, (transition, source))| {
                event(revision, transition, revealed.then_some(*source))
            })
            .collect();
        let mut response: Response = serde_json::from_value(json!({
            "request_id": REQUEST, "admin_operation_id": REQUEST, "status": "succeeded",
            "error": null, "dry_run_preview": null, "game_ledger_id": null, "audit_event_ids": [],
            "effective_revision": null, "progress": null,
            "result": {
                "events": events,
                "watermark": {
                    "evidence_epoch": EPOCH, "source_revision": take.to_string(),
                    "covered_through": "2098-12-31T12:00:00Z"
                },
                "cut_state": "complete", "covered_from": "2098-12-30T00:00:00Z", "next_cursor": null
            },
            "completed_at": "2099-01-01T00:00:06Z", "agent_id": "gpo-10-fixture-agent",
            "agent_build": "fixture-build", "signature": ""
        }))?;
        response.signature = sign(&response, &key)?;
        responses.insert(name.into(), serde_json::to_value(response)?);
    }
    Ok(json!({
        "public_key": URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes()),
        "request": request, "responses": responses
    }))
}

#[test]
fn gpo_10_activity_signed_fixture_covers_every_transition() -> Result<(), WireError> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../../docs/contracts/admin-control/v1/fixtures/gpo-10/activity/activity-list.v1.json",
    );
    let text = serde_json::to_string_pretty(&fixture()?)? + "\n";
    if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_some() {
        std::fs::create_dir_all(path.parent().ok_or("fixture directory")?)?;
        std::fs::write(&path, &text)?;
    }
    assert_eq!(std::fs::read_to_string(&path)?, text);

    let fixture: Value = serde_json::from_str(&text)?;
    let key = SigningKey::from_bytes(&[10; 32]).verifying_key();
    let request: Request = serde_json::from_value(fixture["request"].clone())?;
    verify_signature(&request, &request.signature, &key)?;
    OP.validate_target(&request.target)?;
    OP.validate_params(&request.params)?;
    for (name, response) in fixture["responses"].as_object().ok_or("responses")? {
        OP.validate_result(&response["result"])?;
        // An empty page is not an empty receipt timeline, in either direction.
        assert!(
            Operation::IncidentEvidenceTimelineList
                .validate_result(&response["result"])
                .is_err(),
            "{name}"
        );
        let response: Response = serde_json::from_value(response.clone())?;
        verify_signature(&response, &response.signature, &key)?;
        assert!(matches!(
            response.result,
            Some(OperationResult::IncidentEvidenceActivityList(_))
        ));
    }
    Ok(())
}

#[test]
fn gpo_10_activity_result_is_closed() -> Result<(), WireError> {
    let result = fixture()?["responses"]["succeeded-masked"]["result"].clone();
    for (index, member, value) in [
        (0, "kind", json!("RECONNECTED")),
        (0, "ip_address", json!("192.0.2.1")),
        (1, "sanction_kind", json!("ban_account")),
        (1, "reason_text", json!("text")),
        (2, "reason", json!("logout")),
    ] {
        let mut changed = result.clone();
        changed["events"][index]["transition"][member] = value;
        assert!(OP.validate_result(&changed).is_err(), "{member}");
    }
    let mut changed = result;
    changed["events"][0]["event_type"] = json!("case_linked_game_receipt");
    assert!(OP.validate_result(&changed).is_err());
    Ok(())
}
