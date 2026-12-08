use crate::{Kind, Progress, Request, Response, Status, WireError, sign, verify_signature};
use ed25519_dalek::{SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// One operation payload schema, named by the signed request.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationVersion {
    pub operation: String,
    pub version: u32,
}

/// Capabilities advertised over the authenticated hello exchange.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireVersions {
    pub operations: BTreeSet<OperationVersion>,
    pub result_schema_revisions: BTreeSet<u32>,
}

impl WireVersions {
    pub fn negotiate(mut self, peer: &Self) -> Result<NegotiatedWireVersions, WireError> {
        self.operations
            .retain(|pair| peer.operations.contains(pair));
        self.result_schema_revisions.retain(|number| {
            ResultSchemaRevision::ALL
                .iter()
                .any(|r| r.number() == *number)
                && peer.result_schema_revisions.contains(number)
        });
        let revision = ResultSchemaRevision::ALL
            .into_iter()
            .rfind(|r| self.result_schema_revisions.contains(&r.number()))
            .ok_or("no shared ADM result schema revision")?;
        Ok(NegotiatedWireVersions {
            shared: self,
            revision,
        })
    }
}

#[derive(Debug, Clone)]
pub struct NegotiatedWireVersions {
    shared: WireVersions,
    revision: ResultSchemaRevision,
}

impl NegotiatedWireVersions {
    pub fn allows_operation(&self, operation: &str, version: u32) -> bool {
        self.shared
            .operations
            .iter()
            .any(|pair| pair.operation == operation && pair.version == version)
    }

    pub fn result_schema_revision(&self) -> ResultSchemaRevision {
        self.revision
    }

    pub fn allows_result_schema(&self, revision: ResultSchemaRevision) -> bool {
        self.shared
            .result_schema_revisions
            .contains(&revision.number())
    }
}

/// Revision of the signed result envelope, independent of the operation payload.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ResultSchemaRevision {
    #[default]
    V1,
    V2,
}

impl ResultSchemaRevision {
    pub const ALL: [Self; 2] = [Self::V1, Self::V2];
    pub(crate) const FIELD: &str = "result_schema_revision";

    pub const fn number(self) -> u32 {
        match self {
            Self::V1 => 1,
            Self::V2 => 2,
        }
    }

    pub fn from_envelope(body: &Value) -> Result<Self, WireError> {
        match body
            .as_object()
            .ok_or("result must be an object")?
            .get(Self::FIELD)
        {
            None => Ok(Self::V1),
            Some(value) if value.as_u64() == Some(u64::from(Self::V2.number())) => Ok(Self::V2),
            Some(_) => Err("unknown ADM result schema revision".into()),
        }
    }

    /// Encode an already signed v1 receipt for delivery. Upgrading requires the
    /// original signing key so retained receipts cannot cross a key rotation.
    pub fn encode(self, mut body: Value, key: &SigningKey) -> Result<Value, WireError> {
        if Self::from_envelope(&body)? != Self::V1 {
            return Err("expected a v1 receipt".into());
        }
        let code = body
            .pointer("/error/code")
            .cloned()
            .map(serde_json::from_value::<crate::ErrorCode>)
            .transpose()?;
        let legacy_code = code.map(crate::ErrorCode::legacy_result_code);
        let downgrade = self == Self::V1 && code != legacy_code;
        if self == Self::V2 || downgrade {
            let signature = body["signature"]
                .as_str()
                .ok_or("missing result signature")?;
            verify_signature(&body, signature, &key.verifying_key())?;
            if self == Self::V2 {
                body[Self::FIELD] = json!(self.number());
            } else if let Some(code) = legacy_code {
                body["error"] = json!({"code": code, "message": format!("{code:?}"), "retryable": code.retryable()});
            }
            body["signature"] = json!(sign(&body, key)?);
        }
        Ok(body)
    }

    /// Verify the exact wire frame before deserializing the closed envelope.
    pub fn decode(self, mut body: Value, key: &VerifyingKey) -> Result<Response, WireError> {
        if Self::from_envelope(&body)? != self {
            return Err("unexpected ADM result schema revision".into());
        }
        let signature = body["signature"]
            .as_str()
            .ok_or("missing result signature")?;
        verify_signature(&body, signature, key)?;
        body.as_object_mut()
            .ok_or("result must be an object")?
            .remove(Self::FIELD);
        Ok(serde_json::from_value(body)?)
    }
}

/// A pending account command has progress metadata and a null operation payload.
pub enum PendingAccountResult {
    Accepted,
    InProgress(Progress),
}

impl PendingAccountResult {
    pub fn sign(
        self,
        request: &Request,
        agent_id: &str,
        agent_build: &str,
        game_ledger_id: Option<String>,
        key: &SigningKey,
    ) -> Result<Response, WireError> {
        if request.kind != Kind::Command
            || request.dry_run
            || request
                .target
                .account_ref
                .as_deref()
                .is_none_or(|account| account.trim().is_empty())
        {
            return Err("expected an account command".into());
        }
        let (status, progress) = match self {
            Self::Accepted => (Status::Accepted, None),
            Self::InProgress(progress) if progress.of > 0 && progress.step <= progress.of => {
                (Status::InProgress, Some(progress))
            }
            Self::InProgress(_) => return Err("invalid account command progress".into()),
        };
        let mut response = Response {
            request_id: request.request_id.clone(),
            admin_operation_id: request.admin_operation_id.clone(),
            status,
            error: None,
            result: None,
            dry_run_preview: None,
            game_ledger_id,
            audit_event_ids: Vec::new(),
            effective_revision: None,
            progress,
            completed_at: None,
            agent_id: agent_id.into(),
            agent_build: agent_build.into(),
            signature: String::new(),
        };
        response.signature = sign(&response, key)?;
        Ok(response)
    }
}
