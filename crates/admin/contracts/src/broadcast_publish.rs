//! Operation-local wire types for world.broadcast.publish v1.
use crate::signed_job::{SignedJob, assemble, check_stage_ids};
use crate::{
    EffectJobPlan, EffectJobStage, EnforcementId, ErrorCode, Reason, Request, RiskClass, WireError,
    digest,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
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
    /// End of the deferred job. Set with `stage_ids` and `plan_digest`, or not at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(regex(pattern = r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))]
    pub plan_expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 32))]
    pub stage_ids: Option<Vec<EnforcementId>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::market_moderation::decode_preview_digest"
    )]
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub plan_digest: Option<String>,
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
    /// Digest of the deferred job, once the request signs one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_digest: Option<String>,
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
    /// Operation of the stage that publishes on one Channel.
    pub const CHANNEL_STAGE: &'static str = "world.broadcast.publish.channel";

    /// Build and check the job this request signs: one stage for each Channel
    /// of the scope Game resolved, in the scope's order.
    pub fn signed_job_plan(
        &self,
        request: &Request,
        scope: &BroadcastScope,
    ) -> Result<Option<EffectJobPlan>, ErrorCode> {
        let Some(job) = SignedJob::read(
            request,
            self.plan_expires_at.as_ref(),
            self.stage_ids.as_ref(),
            self.plan_digest.as_ref(),
        )?
        else {
            return Ok(None);
        };
        if job.expires_at != self.broadcast_expires_at {
            return Err(ErrorCode::AdmInvalidParams);
        }
        let plan = Self::job_plan(job.stage_ids, job.expires_at, scope)?;
        job.check(request, &plan)?;
        Ok(Some(plan))
    }

    /// The job for a scope: its digest is what a signer puts into `plan_digest`.
    pub fn job_plan(
        stage_ids: &[EnforcementId],
        deadline: &str,
        scope: &BroadcastScope,
    ) -> Result<EffectJobPlan, ErrorCode> {
        check_stage_ids(stage_ids, scope.channel_ids.len())?;
        let world = scope.world_id.0.as_str();
        let revision = scope.topology_revision.as_str();
        let stages = scope
            .channel_ids
            .iter()
            .zip(stage_ids)
            .map(|(channel, id)| {
                let channel = channel.0.as_str();
                Ok(EffectJobStage {
                    stage_id: id.as_str().into(),
                    operation: Self::CHANNEL_STAGE.into(),
                    deadline: deadline.into(),
                    targets: vec![json!({"world_id": world, "channel_id": channel})],
                    expected_revision_digest: digest(&[
                        world,
                        channel,
                        revision,
                        Self::CHANNEL_STAGE,
                    ])
                    .map_err(|_| ErrorCode::AdmInternal)?,
                    params: json!({"expected_topology_revision": revision}),
                })
            })
            .collect::<Result<_, ErrorCode>>()?;
        assemble(deadline, stage_ids, stages)
    }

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
