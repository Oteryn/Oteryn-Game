//! Operation-local wire types for world.broadcast.publish v1.
use crate::{EnforcementId, Reason, Request, RiskClass, WireError, digest};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct BroadcastWorldId(pub EnforcementId);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct BroadcastChannelId(pub EnforcementId);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum BroadcastAudience {
    Channel { channel_id: BroadcastChannelId },
    World {},
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum BroadcastMessage {
    Text {
        text: String,
    },
    Template {
        template_id: String,
        template_revision: String,
        substitutions: BTreeMap<String, String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BroadcastPublishParams {
    pub audience: BroadcastAudience,
    pub locale: String,
    pub message: BroadcastMessage,
    pub starts_at: String,
    pub broadcast_expires_at: String,
    pub expected_topology_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_digest: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum BroadcastRisk {
    R3,
    R4,
}

impl From<BroadcastRisk> for RiskClass {
    fn from(value: BroadcastRisk) -> Self {
        match value {
            BroadcastRisk::R3 => Self::R3,
            BroadcastRisk::R4 => Self::R4,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BroadcastScope {
    pub world_id: BroadcastWorldId,
    pub channel_ids: Vec<BroadcastChannelId>,
    pub reaches_whole_world: bool,
    pub effective_risk: BroadcastRisk,
    pub topology_revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BroadcastTemplateRevision {
    pub template_id: String,
    pub template_revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BroadcastSchedule {
    pub starts_at: String,
    pub broadcast_expires_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BroadcastPreview {
    pub scope: BroadcastScope,
    pub schedule: BroadcastSchedule,
    pub locale: String,
    pub template: Option<BroadcastTemplateRevision>,
    pub rendered_message: String,
    pub message_digest: String,
}

impl BroadcastPreview {
    /// Operation-specific material that the shared ADM controls bind to approval.
    pub fn intent_digest(
        &self,
        request: &Request,
        reason: &Reason,
        audience: &BroadcastAudience,
        message: &BroadcastMessage,
    ) -> Result<String, WireError> {
        digest(&(
            &request.operation,
            request.operation_version,
            &request.actor.admin_id,
            &request.actor.permission,
            reason,
            request.risk_class,
            self,
            audience,
            message,
        ))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BroadcastPublishResult {
    Preview {
        preview: BroadcastPreview,
        preview_digest: String,
    },
    Scheduled {
        broadcast_id: EnforcementId,
        scope: BroadcastScope,
        message_digest: String,
        schedule: BroadcastSchedule,
    },
}

impl BroadcastPublishParams {
    /// Read signed ADM timestamps at the same precision used by the Game clock.
    pub fn envelope_time_ms(value: &str) -> Option<i64> {
        let time = OffsetDateTime::parse(value, &Rfc3339).ok()?;
        i64::try_from(time.unix_timestamp_nanos().div_euclid(1_000_000)).ok()
    }

    /// Accept one UTC spelling so the approved time has one digest representation.
    pub fn parse_schedule_time(value: &str) -> Option<OffsetDateTime> {
        let time = OffsetDateTime::parse(value, &Rfc3339).ok()?;
        (value.len() == 20 && time.format(&Rfc3339).ok()?.as_str() == value).then_some(time)
    }
}
