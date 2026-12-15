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
        self.validate_payload(&body)?;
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
    pub fn decode(self, body: Value, key: &VerifyingKey) -> Result<Response, WireError> {
        let signature = body["signature"]
            .as_str()
            .ok_or("missing result signature")?;
        verify_signature(&body, signature, key)?;
        self.parse_retained(body)
    }

    /// Decode trusted journal storage after the caller has established its
    /// provenance. The returned signature still covers the original frame.
    pub fn parse_retained(self, mut body: Value) -> Result<Response, WireError> {
        if Self::from_envelope(&body)? != self {
            return Err("unexpected ADM result schema revision".into());
        }
        self.validate_payload(&body)?;
        body.as_object_mut()
            .ok_or("result must be an object")?
            .remove(Self::FIELD);
        Ok(serde_json::from_value(body)?)
    }

    fn validate_payload(self, body: &Value) -> Result<(), WireError> {
        let staff = body["result"].get("staff_result").is_some();
        let account_pending = body["progress"]["text"] == PLATFORM_ACCOUNT_ENFORCEMENT;
        if self == Self::V1 && (staff || account_pending) {
            return Err("staff results require ADM result revision 2".into());
        }
        if account_pending
            && (body["status"] != "in_progress"
                || !is_platform_account_pending(body)
                || !body["result"].is_null()
                || !body["error"].is_null()
                || !body["dry_run_preview"].is_null()
                || !body["completed_at"].is_null()
                || !body["game_ledger_id"].is_string())
        {
            return Err("invalid pending Platform account receipt".into());
        }
        if staff
            && (body["status"] != "succeeded"
                || !body["error"].is_null()
                || !body["dry_run_preview"].is_null()
                || !body["completed_at"].is_string())
        {
            return Err("invalid completed staff receipt".into());
        }
        Ok(())
    }
}

/// A closed revision 2 result nested unchanged in the effect ledger proof.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "Value", into = "Value")]
pub struct RevisionTwoReceipt(Value);

impl RevisionTwoReceipt {
    pub fn response(&self) -> Result<Response, WireError> {
        ResultSchemaRevision::V2.parse_retained(self.0.clone())
    }
}

impl TryFrom<Value> for RevisionTwoReceipt {
    type Error = WireError;

    fn try_from(body: Value) -> Result<Self, Self::Error> {
        ResultSchemaRevision::V2.parse_retained(body.clone())?;
        Ok(Self(body))
    }
}

impl From<RevisionTwoReceipt> for Value {
    fn from(receipt: RevisionTwoReceipt) -> Self {
        receipt.0
    }
}

/// A pending account command has progress metadata and a null operation payload.
pub enum PendingAccountResult {
    Accepted,
    InProgress(Progress),
    PlatformAccountEnforcement,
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
            Self::PlatformAccountEnforcement
                if request.target.character_id.is_none()
                    && is_platform_account_operation(request)
                    && game_ledger_id.is_some() =>
            {
                (
                    Status::InProgress,
                    Some(Progress {
                        step: 1,
                        of: 2,
                        text: PLATFORM_ACCOUNT_ENFORCEMENT.into(),
                    }),
                )
            }
            Self::PlatformAccountEnforcement => {
                return Err("expected a recorded account enforcement request".into());
            }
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

/// The closed v2 pending code carried in the existing progress fields.
pub const PLATFORM_ACCOUNT_ENFORCEMENT: &str = "Platform account enforcement applies";

pub fn is_platform_account_pending(body: &Value) -> bool {
    body["progress"]["text"] == PLATFORM_ACCOUNT_ENFORCEMENT
        && body["progress"]["step"] == 1
        && body["progress"]["of"] == 2
}

/// The ADM-01 aliases that used to own account restrictions in Game.
pub fn is_legacy_account_enforcement(request: &Request) -> bool {
    match request.operation.as_str() {
        "sanction.ban.account" => true,
        "sanction.revoke" => request.params["profile"] == "ban_account",
        _ => false,
    }
}

pub fn is_platform_account_operation(request: &Request) -> bool {
    matches!(request.operation.as_str(), "staff.ban" | "staff.unban")
        || is_legacy_account_enforcement(request)
}
