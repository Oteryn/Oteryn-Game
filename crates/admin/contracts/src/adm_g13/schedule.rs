//! Canonical binding of one authorized future stage to a native raid.
use super::RaidScheduleParams;
use crate::{EffectJobPlan, EffectJobStage, EnforcementId, WireError, digest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const OPERATION: &str = "world.raid.schedule.fire";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Revisions {
    pub bundle_digest: String,
    pub raid_state_digest: String,
    pub channel_set_digest: String,
}

impl Revisions {
    pub fn digest(&self) -> Result<String, WireError> {
        digest(&("oteryn.adm-raid-schedule-revisions.v1", self))
    }
}

/// The parent operation and deferred stage IDs are a pair of distinct UUIDv7s.
/// Flip the least significant bit to derive one from the other. Platform can
/// reserve the parent operation ID before issuing the separate dry run.
pub fn schedule_id(stage: &EnforcementId) -> Result<EnforcementId, WireError> {
    let mut parent = stage.as_str().to_owned();
    let Some(last) = parent.pop().and_then(|digit| digit.to_digit(16)) else {
        return Err("invalid ADM raid stage identity".into());
    };
    let paired = char::from_digit(last ^ 1, 16).ok_or("invalid ADM raid stage identity")?;
    parent.push(paired);
    parent.try_into().map_err(Into::into)
}

pub fn job(
    params: &RaidScheduleParams,
    targets: Vec<Value>,
    expected: &Revisions,
) -> Result<EffectJobPlan, WireError> {
    Ok(EffectJobPlan {
        contract: "oteryn.admin-effect-job.v1".into(),
        job_id: schedule_id(&params.stage_id)?.as_str().into(),
        expires_at: params.plan_expires_at.clone(),
        stages: vec![EffectJobStage {
            stage_id: params.stage_id.as_str().into(),
            operation: OPERATION.into(),
            deadline: params.plan_expires_at.clone(),
            targets,
            expected_revision_digest: expected.digest()?,
            params: json!({
                "raid_key": params.raid_key.as_str(),
                "scheduled_at_ms": params.scheduled_at_ms,
                "start_before_ms": params.start_before_ms,
            }),
        }],
    })
}
