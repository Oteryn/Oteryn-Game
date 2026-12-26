//! Whether the Game applied one Platform account-security revocation, and what is still open.
use crate::EnforcementId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionRevocationStatusParams {
    pub revocation_id: EnforcementId,
    pub account_id: EnforcementId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionRevocationState {
    // The Game holds no receipt for this ID.
    NotReceived,
    // The receipt is stored and a revoked session of the account is still open.
    AppliedReleasePending,
    // The receipt is stored and no revoked session of the account is open now.
    AppliedNoRevokedSession,
}

/// The Platform cause numbers of the revocation stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(try_from = "u8", into = "u8")]
#[schemars(!try_from, !into)]
pub struct SessionRevocationCause(#[schemars(range(min = 1, max = 4))] u8);

impl TryFrom<u8> for SessionRevocationCause {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if (1..=4).contains(&value) {
            Ok(Self(value))
        } else {
            Err("expected a cause from 1 to 4")
        }
    }
}

impl From<SessionRevocationCause> for u8 {
    fn from(value: SessionRevocationCause) -> Self {
        value.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionControl {
    Connected,
    Lost,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevokedOpenSession {
    pub world_id: EnforcementId,
    pub character_id: EnforcementId,
    pub session_generation: String,
    pub control: SessionControl,
}

/// Times are Unix milliseconds and generations are decimal, both as strings.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionRevocationStatus {
    pub state: SessionRevocationState,
    pub cause: Option<SessionRevocationCause>,
    pub native_security_generation: Option<String>,
    pub effective_at_ms: Option<String>,
    pub account_floor_generation: Option<String>,
    /// The revoked session of the account that is still open in the signed World.
    pub open_session: Option<RevokedOpenSession>,
    pub open_session_outside_scope: bool,
    pub stream_last_read_at_ms: Option<String>,
    pub stream_fresh: bool,
    pub observed_at_ms: String,
}

#[cfg(test)]
mod tests {
    use crate::{Operation, Request, Response, WireError};
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use ed25519_dalek::SigningKey;
    use serde_json::{Value, json};
    use std::path::Path;

    const OP: Operation = Operation::AccountSessionRevocationStatusGet;
    const WORLD: &str = "2a020304-0506-7008-800a-0b0c0d0e0f2a";
    const ACCOUNT: &str = "35020304-0506-7008-800a-0b0c0d0e0f35";
    const CHARACTER: &str = "2b020304-0506-7008-800a-0b0c0d0e0f2b";
    const REVOCATION: &str = "0197b300-8000-7000-8000-000000001801";
    const REQUEST: &str = "0197b300-8000-7000-8000-000000001811";

    fn fixture() -> Result<Value, WireError> {
        let key = SigningKey::from_bytes(&[4; 32]);
        let mut request: Request = serde_json::from_value(json!({
            "contract": crate::CONTRACT, "operation": OP.name(), "operation_version": 1,
            "kind": "query", "request_id": REQUEST, "admin_operation_id": REQUEST,
            "target": {"world_id": WORLD, "node_id": null, "character_id": null, "account_ref": null},
            "params": {"revocation_id": REVOCATION, "account_id": ACCOUNT}, "dry_run": false,
            "actor": {
                "admin_id": "gpo-kick-requester", "roles": ["senior_gm"], "permission": OP.permission(),
                "mfa_at": "2099-01-01T00:00:05Z", "step_up_at": null,
                "ip_hash": "fixture-operator", "session_ref": "fixture-session"
            },
            "reason": {"code": "STAFF_KICK", "text": "Check the account kick", "ticket_ref": "GPO-4"},
            "approvals": [], "risk_class": "R1",
            "issued_at": "2099-01-01T00:00:05Z", "expires_at": "2099-01-01T00:05:05Z",
            "nonce": "BAQEBAQEBAQEBAQEBAQEBA", "signer_key_id": "gpo-4-fixture-key",
            "signature": ""
        }))?;
        request.signature = crate::sign(&request, &key)?;

        let session = json!({
            "world_id": WORLD, "character_id": CHARACTER, "session_generation": "7",
            "control": "connected"
        });
        let mut responses = serde_json::Map::new();
        for (state, open, outside, fresh) in [
            ("not_received", Value::Null, false, false),
            ("applied_release_pending", session, false, true),
            ("applied_release_pending", Value::Null, true, true),
            ("applied_no_revoked_session", Value::Null, false, true),
        ] {
            let received = state != "not_received";
            let known = |value: Value| if received { value } else { Value::Null };
            let mut response: Response = serde_json::from_value(json!({
                "request_id": REQUEST, "admin_operation_id": REQUEST,
                "status": "succeeded", "dry_run_preview": null, "error": null, "progress": null,
                "effective_revision": null, "audit_event_ids": [], "game_ledger_id": null,
                "result": {
                    "state": state, "cause": known(json!(4)),
                    "native_security_generation": known(json!("12")),
                    "effective_at_ms": known(json!("4070908800000")),
                    "account_floor_generation": known(json!("12")),
                    "open_session": open, "open_session_outside_scope": outside,
                    "stream_last_read_at_ms": "4070908804000", "stream_fresh": fresh,
                    "observed_at_ms": if fresh { "4070908806000" } else { "4070908866000" }
                },
                "completed_at": "2099-01-01T00:00:06Z",
                "agent_id": "gpo-4-fixture-agent", "agent_build": "fixture-build", "signature": ""
            }))?;
            response.signature = crate::sign(&response, &key)?;
            let name = if outside {
                "applied_release_pending_outside_scope"
            } else {
                state
            };
            responses.insert(name.into(), serde_json::to_value(response)?);
        }
        Ok(json!({
            "public_key": URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes()),
            "request": request, "responses": responses
        }))
    }

    #[test]
    fn gpo_4_revocation_status_signed_fixture_covers_every_state() -> Result<(), WireError> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../../docs/contracts/admin-control/v1/fixtures/gpo-4/account-session-revocation-status.v1.json",
        );
        let text = serde_json::to_string_pretty(&fixture()?)? + "\n";
        if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_some() {
            std::fs::write(&path, &text)?;
        }
        assert_eq!(std::fs::read_to_string(&path)?, text);

        let fixture: Value = serde_json::from_str(&text)?;
        let key = SigningKey::from_bytes(&[4; 32]).verifying_key();
        let request: Request = serde_json::from_value(fixture["request"].clone())?;
        crate::verify_signature(&request, &request.signature, &key)?;
        OP.validate_target(&request.target)?;
        OP.validate_params(&request.params)?;
        for response in fixture["responses"]
            .as_object()
            .ok_or("responses")?
            .values()
        {
            OP.validate_result(&response["result"])?;
            let response: Response = serde_json::from_value(response.clone())?;
            crate::verify_signature(&response, &response.signature, &key)?;
        }
        Ok(())
    }

    #[test]
    fn gpo_4_revocation_status_request_and_result_are_closed() -> Result<(), WireError> {
        let fixture = fixture()?;
        for (member, value) in [
            ("revocation_id", Value::Null),
            ("revocation_id", json!("1")),
            ("account_id", json!(ACCOUNT.to_uppercase())),
            ("other", json!(1)),
        ] {
            let mut params = fixture["request"]["params"].clone();
            params[member] = value;
            assert!(OP.validate_params(&params).is_err(), "{member}");
        }
        for (member, value) in [
            ("world_id", Value::Null),
            ("node_id", json!(WORLD)),
            ("character_id", json!(CHARACTER)),
            ("account_ref", json!(ACCOUNT)),
        ] {
            let mut target = fixture["request"]["target"].clone();
            target[member] = value;
            let target = serde_json::from_value(target)?;
            assert!(OP.validate_target(&target).is_err(), "{member}");
        }
        let mut result = fixture["responses"]["applied_no_revoked_session"]["result"].clone();
        result["cause"] = json!(5);
        assert!(OP.validate_result(&result).is_err());
        Ok(())
    }
}
