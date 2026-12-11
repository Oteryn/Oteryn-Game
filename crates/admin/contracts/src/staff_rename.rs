//! Character Authority staff rename profile carried by ADM-01.
use crate::{Request, Target, WireError, digest};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const ISSUER: &str = "OTERYN_PLATFORM_CHARACTER_STAFF_AUTHORITY";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StaffRenameParams {
    pub expected_character_revision: String,
    pub requested_name: String,
    pub evidence_ref: String,
    pub namelock_ref: Option<NamelockRef>,
    pub preview_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NamelockRef {
    pub sanction_stream_id: String,
    pub decision_revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StaffRenameResult {
    pub previous_name: String,
    pub name: String,
    pub character_revision: String,
    pub projection_epoch: String,
    pub projection_revision: String,
}

pub(crate) fn validate_staff_rename_target(target: &Target) -> Result<(), WireError> {
    if target.node_id.is_none()
        && [&target.world_id, &target.account_ref, &target.character_id]
            .into_iter()
            .all(|id| id.as_deref().is_some_and(uuid7))
    {
        return Ok(());
    }
    Err("staff rename requires only a World, account and Character target".into())
}

pub(crate) fn uuid7(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok_and(|uuid| {
        uuid.get_version_num() == 7
            && uuid.get_variant() == uuid::Variant::RFC4122
            && uuid.to_string() == value
    })
}

fn revision(value: &str, limit: u64) -> bool {
    value
        .parse::<u64>()
        .is_ok_and(|parsed| parsed > 0 && parsed <= limit && parsed.to_string() == value)
}

pub fn staff_rename_reference(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 128 && !value.chars().any(char::is_control)
}

impl StaffRenameParams {
    pub(crate) fn validate(&self) -> Result<(), WireError> {
        if !revision(&self.expected_character_revision, u64::MAX)
            || self.requested_name.len() > 128
            || !staff_rename_reference(&self.evidence_ref)
            || self.namelock_ref.as_ref().is_some_and(|reference| {
                !uuid7(&reference.sanction_stream_id)
                    || !revision(&reference.decision_revision, i64::MAX as u64)
            })
            || self.preview_digest.as_ref().is_some_and(|d| {
                use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
                URL_SAFE_NO_PAD
                    .decode(d)
                    .map_or(true, |bytes| bytes.len() != 32)
            })
        {
            return Err("invalid staff rename parameter".into());
        }
        Ok(())
    }

    /// Bind the same intent across the separately issued preview and execution.
    pub fn effect_intent(&self, request: &Request) -> Result<String, WireError> {
        digest(&(
            ISSUER,
            &request.operation,
            request.operation_version,
            &request.actor.admin_id,
            &request.target,
            &request.reason,
            &self.expected_character_revision,
            &self.requested_name,
            &self.evidence_ref,
            &self.namelock_ref,
        ))
    }

    /// Delivery freshness and signing key rotation do not change logical intent.
    pub(crate) fn binding(&self, request: &Request) -> Result<String, WireError> {
        digest(&(
            self.effect_intent(request)?,
            request.dry_run,
            &self.preview_digest,
        ))
    }
}

#[cfg(test)]
mod tests;
