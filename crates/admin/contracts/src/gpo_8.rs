//! Closed operation v1 for the R2 Character Appearance correction.
use crate::{ErrorCode, Operation, Request, RiskClass, WireError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutfitCorrectionParams {
    pub outfit_key: String,
    pub colours: [u16; 4],
    pub addons: u8,
    pub mount_key: Option<String>,
    pub content_revision: String,
    pub expected_appearance_revision: String,
    pub expected_entitlement_revision: String,
    pub evidence_ref: String,
}

impl OutfitCorrectionParams {
    pub(crate) fn validate(&self) -> Result<(), WireError> {
        let key = |s: &str| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
        };
        let revision = &self.expected_appearance_revision;
        let entitlement = self.expected_entitlement_revision.strip_prefix("sha256:");
        if !key(&self.outfit_key)
            || self.mount_key.as_deref().is_some_and(|s| !key(s))
            || !key(&self.content_revision)
            || !key(&self.evidence_ref)
            || !revision
                .parse::<u64>()
                .is_ok_and(|n| n > 0 && n.to_string() == *revision)
            || !entitlement.is_some_and(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
        {
            return Err("invalid outfit correction parameters".into());
        }
        Ok(())
    }
}

pub(crate) fn validate_controls(request: &Request) -> Result<(), ErrorCode> {
    if request.risk_class != RiskClass::R2 {
        return Err(ErrorCode::AdmRiskClassMismatch);
    }
    if request.actor.permission != Operation::CharacterOutfitCorrect.permission() {
        return Err(ErrorCode::AdmForbidden);
    }
    if request.dry_run || !request.approvals.is_empty() {
        return Err(ErrorCode::AdmInvalidParams);
    }
    if request.reason.as_ref().is_none_or(|reason| {
        reason.code.trim().is_empty()
            || reason.text.trim().is_empty()
            || reason.ticket_ref.as_deref().is_none_or(|ticket| {
                ticket.trim().is_empty()
                    || ticket.len() > 128
                    || ticket.chars().any(char::is_control)
            })
    }) {
        return Err(ErrorCode::AdmControlMissing);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutfitDisplayLook {
    pub outfit_key: String,
    pub colours: [u16; 4],
    pub addons: u8,
    pub mount_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutfitCorrectionResult {
    pub display_look: OutfitDisplayLook,
    pub appearance_revision: String,
    pub character_revision: String,
    pub projection_revision: String,
}
