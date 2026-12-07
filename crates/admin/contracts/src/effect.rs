use crate::{Request, WireError, digest};

/// Canonical Game effect intent shared by preview and execution. Delivery,
/// approval and execution-only preview data are outside the intent.
pub fn effect_intent_digest(request: &Request) -> Result<String, WireError> {
    let mut params = request.params.clone();
    params
        .as_object_mut()
        .ok_or("ADM params must be an object")?
        .remove("preview_digest");
    digest(&(
        "oteryn.adm-effect-intent.v1",
        &request.operation,
        request.operation_version,
        &request.actor.admin_id,
        &request.actor.permission,
        &request.reason,
        request.risk_class,
        &request.target,
        params,
    ))
}

/// The command additionally fixes preview versus execution and the expected
/// approval preview. Fresh delivery credentials cannot change either.
pub fn effect_command_digest(request: &Request) -> Result<String, WireError> {
    digest(&(
        "oteryn.adm-effect-command.v1",
        effect_intent_digest(request)?,
        request.dry_run,
        request.params.get("preview_digest"),
    ))
}

const PREVIEW_CONTRACT: &str = "oteryn.admin-effect-preview.v1";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewSession {
    pub game_session_id: String,
    pub generation: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PreviewImpact {
    GuildRename(crate::GuildRenameResult),
    MarketOfferCancel {
        plan: crate::MarketCancelImpact,
    },
    PlayerKick {
        node_id: String,
        channel_id: String,
        session: PreviewSession,
    },
    WorldState {
        world_id: String,
        previous_revision: Option<String>,
        previous_state: crate::WorldState,
        state: crate::WorldState,
        sessions: Vec<PreviewSession>,
    },
}

/// Canonical preview artifact. Delivery metadata and approval objects are
/// excluded, allowing an execution request to reproduce a preview.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectPreview {
    contract: String,
    operation: String,
    operation_version: u32,
    intent_digest: String,
    target: crate::Target,
    impact: PreviewImpact,
}

impl EffectPreview {
    pub fn new(request: &Request, impact: PreviewImpact) -> Result<Self, WireError> {
        let operation = match &impact {
            PreviewImpact::GuildRename(_) => crate::Operation::GuildRename,
            PreviewImpact::MarketOfferCancel { .. } => crate::Operation::MarketOfferCancel,
            PreviewImpact::PlayerKick { .. } => crate::Operation::PlayerKick,
            PreviewImpact::WorldState { .. } => crate::Operation::WorldStateSet,
        };
        if request.operation != operation.name()
            || !operation.supports_version(request.operation_version)
        {
            return Err("preview impact does not match the operation version".into());
        }
        Ok(Self {
            contract: PREVIEW_CONTRACT.into(),
            operation: request.operation.clone(),
            operation_version: request.operation_version,
            intent_digest: effect_intent_digest(request)?,
            target: request.target.clone(),
            impact,
        })
    }

    pub fn digest(&self) -> Result<String, WireError> {
        digest(self)
    }

    pub fn require_match(&self, request: &Request) -> Result<(), crate::ErrorCode> {
        let selected = request
            .params
            .get("preview_digest")
            .and_then(serde_json::Value::as_str);
        if self.intent_digest
            != effect_intent_digest(request).map_err(|_| crate::ErrorCode::AdmInternal)?
            || ((selected.is_some() || request.risk_class == crate::RiskClass::R4)
                && selected
                    != Some(
                        self.digest()
                            .map_err(|_| crate::ErrorCode::AdmInternal)?
                            .as_str(),
                    ))
        {
            return Err(crate::ErrorCode::AdmPreviewStale);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedEffectPreview {
    pub preview: EffectPreview,
    pub preview_digest: String,
    pub signature: String,
}

impl SignedEffectPreview {
    pub fn issue(
        preview: EffectPreview,
        key: &ed25519_dalek::SigningKey,
    ) -> Result<Self, WireError> {
        let mut proof = Self {
            preview_digest: preview.digest()?,
            preview,
            signature: String::new(),
        };
        proof.signature = crate::sign(&proof, key)?;
        Ok(proof)
    }

    pub fn verify(&self, key: &ed25519_dalek::VerifyingKey) -> Result<(), WireError> {
        if self.preview.contract != PREVIEW_CONTRACT
            || self.preview.digest()? != self.preview_digest
        {
            return Err("invalid ADM preview binding".into());
        }
        crate::verify_signature(self, &self.signature, key)
    }
}

/// Evidence provisioned by Game control after an independent administrator
/// approves an exact Game preview. It accompanies the existing approval
/// reference through the Game authority store, outside the ADM v1 envelope.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectApprovalEvidence {
    pub contract: String,
    pub approval_id: String,
    pub operation_id: String,
    pub requester: String,
    pub approver: String,
    pub approved_at: String,
    pub approver_step_up_at: String,
    pub authority_revision: i64,
    pub approval_revision: i64,
    pub preview_digest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectLedgerStatus {
    IssuedUnknown,
    NoEffect,
    Committed,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoEffectReceipt {
    pub ledger_id: String,
    pub reason: crate::ErrorCode,
    pub closed_at: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum EffectLedgerReceipt {
    Agent(Box<crate::Response>),
    MarketCancelPreview(Box<crate::MarketCancelPreviewReceipt>),
    Node(Box<crate::NodeReceipt>),
    NoEffect(NoEffectReceipt),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectLedgerEvidence {
    pub contract: String,
    pub issuer: String,
    pub admin_operation_id: String,
    pub intent_digest: String,
    pub request_id: String,
    pub original_agent_id: String,
    pub original_owner_epoch: u64,
    pub current_agent_id: String,
    pub current_owner_epoch: u64,
    pub status: EffectLedgerStatus,
    pub receipt: Option<EffectLedgerReceipt>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedEffectLedger {
    pub evidence: EffectLedgerEvidence,
    pub signature: String,
}

impl SignedEffectLedger {
    pub fn issue(
        evidence: EffectLedgerEvidence,
        key: &ed25519_dalek::SigningKey,
    ) -> Result<Self, WireError> {
        let mut proof = Self {
            evidence,
            signature: String::new(),
        };
        proof.validate()?;
        proof.signature = crate::sign(&proof, key)?;
        Ok(proof)
    }

    pub fn verify(&self, key: &ed25519_dalek::VerifyingKey) -> Result<(), WireError> {
        self.validate()?;
        crate::verify_signature(self, &self.signature, key)
    }

    fn validate(&self) -> Result<(), WireError> {
        use EffectLedgerReceipt as R;
        use EffectLedgerStatus as S;
        let e = &self.evidence;
        let shape = match (e.status, &e.receipt) {
            (S::IssuedUnknown, None) | (S::NoEffect, Some(R::NoEffect(_))) => true,
            (S::Committed, Some(R::Agent(r))) => {
                r.request_id == e.request_id
                    && r.admin_operation_id == e.admin_operation_id
                    && r.agent_id == e.original_agent_id
            }
            (S::Committed, Some(R::Node(r))) => {
                r.request_id == e.request_id && r.operation_id == e.admin_operation_id
            }
            (S::Committed, Some(R::MarketCancelPreview(r))) => {
                r.request_id == e.request_id && r.operation_id == e.admin_operation_id
            }
            _ => false,
        };
        if e.contract != "oteryn.admin-effect-ledger.v1"
            || e.original_owner_epoch == 0
            || e.original_owner_epoch > e.current_owner_epoch
            || !shape
        {
            return Err("invalid ADM reconciliation proof".into());
        }
        Ok(())
    }
}
