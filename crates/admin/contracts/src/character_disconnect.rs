use crate::{
    EnforcementId, ErrorCode, Operation, Request, RiskClass, SessionGeneration, WireError, digest,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CharacterDisconnectParams {
    pub channel_id: EnforcementId,
    pub active_session_id: EnforcementId,
    pub session_generation: SessionGeneration,
    pub expected_session_revision: SessionGeneration,
    #[schemars(length(min = 43, max = 43), regex(pattern = "^[A-Za-z0-9_-]+$"))]
    pub preview_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisconnectedSession {
    pub world_id: EnforcementId,
    pub channel_id: EnforcementId,
    pub character_id: EnforcementId,
    pub active_session_id: EnforcementId,
    pub session_generation: SessionGeneration,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "end_state", rename_all = "snake_case", deny_unknown_fields)]
pub enum CharacterDisconnectResult {
    AlreadyOffline {
        session: DisconnectedSession,
    },
    Ended {
        session: DisconnectedSession,
        ended_at: String,
        end_event_ref: EnforcementId,
    },
}

impl CharacterDisconnectParams {
    /// The shared ADM verifier handles trust, deadlines and nonce admission.
    pub fn validate_controls(&self, request: &Request) -> Result<(), ErrorCode> {
        if request.actor.permission != Operation::CharacterSessionDisconnect.permission()
            || request.actor.admin_id.trim().is_empty()
        {
            return Err(ErrorCode::AdmForbidden);
        }
        if request.risk_class != RiskClass::R3 {
            return Err(ErrorCode::AdmRiskClassMismatch);
        }
        if !request.approvals.is_empty() {
            return Err(ErrorCode::AdmInvalidParams);
        }
        if request.reason.as_ref().is_none_or(|reason| {
            reason.code.trim().is_empty()
                || reason.text.trim().is_empty()
                || reason
                    .ticket_ref
                    .as_deref()
                    .is_none_or(|ticket| ticket.trim().is_empty())
        }) {
            return Err(ErrorCode::AdmControlMissing);
        }
        match (request.dry_run, self.preview_digest.as_deref()) {
            (true, None) => Ok(()),
            (false, None) => Err(ErrorCode::AdmPreviewStale),
            (false, Some(value))
                if URL_SAFE_NO_PAD
                    .decode(value)
                    .is_ok_and(|bytes| bytes.len() == 32) =>
            {
                Ok(())
            }
            _ => Err(ErrorCode::AdmInvalidParams),
        }
    }
}

/// Base ADM-01 has a single configured Platform issuer with rotatable signing
/// keys. Include stable actor, case and scope in the binding across key rotation.
pub(crate) fn command_binding(request: &Request) -> Result<String, WireError> {
    digest(&(
        "oteryn-platform",
        &request.operation,
        request.operation_version,
        request.dry_run,
        &request.target,
        &request.actor.admin_id,
        &request.actor.permission,
        &request.reason,
        &request.params,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NodeAdminReply, NodeCommand, Response, Status, verify_signature};
    use ed25519_dalek::VerifyingKey;
    use serde_json::Value;
    use std::path::Path;

    #[test]
    fn disconnect_fixtures_verify_as_closed_signed_v1_envelopes() -> Result<(), WireError> {
        let schemas =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-control/v1");
        let fixtures = schemas.join("fixtures/gpo-3");
        let read = |name: &str| std::fs::read_to_string(fixtures.join(name));
        let keys: Value = serde_json::from_str(&read("fixture-keys.json")?)?;
        let key = |name: &str| {
            let bytes =
                URL_SAFE_NO_PAD.decode(keys[name].as_str().ok_or("missing fixture key")?)?;
            Ok::<_, WireError>(VerifyingKey::from_bytes(
                &bytes.try_into().map_err(|_| "fixture key length")?,
            )?)
        };
        let signer = key("platform_public_key")?;
        let agent = key("agent_public_key")?;
        let operation = Operation::CharacterSessionDisconnect;

        for file in ["preview", "execute", "offline-preview", "offline-execute"] {
            let request: Request = serde_json::from_str(&read(&format!("{file}.request.json"))?)?;
            verify_signature(&request, &request.signature, &signer)?;
            assert_eq!(request.operation_version, 1);
            let NodeCommand::CharacterSessionDisconnect(params) =
                NodeCommand::decode(&request).map_err(|e| format!("{e:?}"))?
            else {
                return Err("unexpected fixture request operation".into());
            };
            params
                .validate_controls(&request)
                .map_err(|e| format!("{e:?}"))?;
        }
        for file in ["preview", "offline-preview", "ended", "offline"] {
            let bytes = read(&format!("{file}.result.json"))?;
            let value: Value = serde_json::from_str(&bytes)?;
            let response: Response = serde_json::from_str(&bytes)?;
            verify_signature(&response, &response.signature, &agent)?;
            assert_eq!(response.status, Status::Succeeded);
            if file.ends_with("preview") {
                assert!(response.dry_run_preview.is_some());
                assert!(response.result.is_none());
            } else {
                operation.validate_result(&value["result"])?;
                let mut open = value["result"].clone();
                open["unexpected"] = serde_json::json!(true);
                assert!(operation.validate_result(&open).is_err());
            }
        }
        let refusals: std::collections::BTreeMap<String, Response> =
            serde_json::from_str(&read("refusals.result.json")?)?;
        for (code, response) in refusals {
            verify_signature(&response, &response.signature, &agent)?;
            let error = response.error.ok_or("missing fixture refusal")?;
            assert_eq!(serde_json::to_value(error.code)?, code);
            assert_eq!(error.retryable, error.code.retryable());
            let status = if error.code == ErrorCode::AdmExpired {
                Status::Expired
            } else {
                Status::Rejected
            };
            assert_eq!(response.status, status);
            assert!(response.result.is_none());
        }
        let pending: NodeAdminReply = serde_json::from_str(&read("pending.node-reply.json")?)?;
        assert!(matches!(
            pending,
            NodeAdminReply::CharacterDisconnectPending
        ));
        for (name, expected) in crate::schemas()? {
            assert_eq!(std::fs::read_to_string(schemas.join(name))?, expected);
        }
        Ok(())
    }
}
