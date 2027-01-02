//! Version 1 World maintenance command and the Game's frozen job plan.
use crate::signed_job::{SignedJob, assemble, check_stage_ids};
use crate::{EffectJobPlan, EffectJobStage, EnforcementId, ErrorCode, Request, Target, digest};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MaintenanceAction {
    EnterMaintenance,
    ExitMaintenance,
    Drain,
    Restart,
}

impl MaintenanceAction {
    pub const PERMISSIONS: [&'static str; 3] = [
        "game.world.maintenance.set",
        "game.world.drain",
        "game.world.restart",
    ];

    pub const fn permission(self) -> &'static str {
        match self {
            Self::EnterMaintenance | Self::ExitMaintenance => Self::PERMISSIONS[0],
            Self::Drain => Self::PERMISSIONS[1],
            Self::Restart => Self::PERMISSIONS[2],
        }
    }

    /// The ordered stages of an action, each with the grant it needs.
    pub const fn stages(self) -> &'static [(MaintenanceStageKind, &'static str)] {
        use MaintenanceStageKind as K;
        const SET: &str = MaintenanceAction::PERMISSIONS[0];
        const DRAIN: &str = MaintenanceAction::PERMISSIONS[1];
        const RESTART: &str = MaintenanceAction::PERMISSIONS[2];
        match self {
            Self::EnterMaintenance => &[(K::CloseAdmission, SET)],
            Self::ExitMaintenance => &[(K::VerifyReadiness, SET), (K::OpenAdmission, SET)],
            Self::Drain => &[(K::CloseAdmission, DRAIN), (K::Drain, DRAIN)],
            Self::Restart => &[
                (K::CloseAdmission, DRAIN),
                (K::Drain, DRAIN),
                (K::Save, RESTART),
                (K::Restart, RESTART),
                (K::VerifyReadiness, RESTART),
            ],
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceParams {
    pub action: MaintenanceAction,
    pub maintenance_window_id: crate::EnforcementId,
    pub expected_runtime_revision: String,
    pub expected_owner_epoch: String,
    pub expected_build_revision: String,
    pub readiness_ref: Option<String>,
    /// End of the deferred job. Set with `stage_ids` and `plan_digest`, or not at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(regex(pattern = r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))]
    pub plan_expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 5))]
    pub stage_ids: Option<Vec<crate::EnforcementId>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::market_moderation::decode_preview_digest"
    )]
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub plan_digest: Option<String>,
    pub preview_digest: Option<String>,
}

impl MaintenanceParams {
    /// Build and check the job this request signs: one stage for each step of
    /// the action, all on the signed target.
    pub fn signed_job_plan(
        &self,
        request: &Request,
        window: &MaintenanceWindow,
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
        let seconds = |value: &str| {
            crate::BroadcastPublishParams::parse_schedule_time(value).map(|t| t.unix_timestamp())
        };
        let end = seconds(job.expires_at).ok_or(ErrorCode::AdmInvalidParams)?;
        let window_end: i64 = window
            .ends_at_unix_us
            .parse()
            .map_err(|_| ErrorCode::AdmInternal)?;
        let envelope_end = crate::BroadcastPublishParams::envelope_time_ms(&request.expires_at)
            .ok_or(ErrorCode::AdmExpired)?;
        // The job outlives its envelope and stays inside the approved window.
        if end.saturating_mul(1_000) < envelope_end || end.saturating_mul(1_000_000) > window_end {
            return Err(ErrorCode::AdmInvalidParams);
        }
        let plan = self.job_plan(job.stage_ids, job.expires_at, &request.target)?;
        job.check(request, &plan)?;
        Ok(Some(plan))
    }

    /// The job for a target: its digest is what a signer puts into `plan_digest`.
    pub fn job_plan(
        &self,
        stage_ids: &[EnforcementId],
        deadline: &str,
        target: &Target,
    ) -> Result<EffectJobPlan, ErrorCode> {
        let kinds = self.action.stages();
        check_stage_ids(stage_ids, kinds.len())?;
        let world = target
            .world_id
            .as_deref()
            .ok_or(ErrorCode::AdmInvalidParams)?;
        let window = self.maintenance_window_id.as_str();
        let build = self.expected_build_revision.as_str();
        let stages = kinds
            .iter()
            .zip(stage_ids)
            .enumerate()
            .map(|(index, ((kind, permission), id))| {
                let operation = format!("world.maintenance.{}", kind.name());
                // The first stage starts from the previewed revision and epoch.
                // Its own effects may move both, so later stages bind only
                // what stays fixed for the whole job.
                let expected_revision_digest = if index == 0 {
                    digest(&[
                        world,
                        window,
                        &self.expected_runtime_revision,
                        &self.expected_owner_epoch,
                        build,
                        &operation,
                    ])
                } else {
                    digest(&[world, window, build, &operation])
                }
                .map_err(|_| ErrorCode::AdmInternal)?;
                Ok(EffectJobStage {
                    stage_id: id.as_str().into(),
                    operation,
                    deadline: deadline.into(),
                    targets: vec![json!(target)],
                    expected_revision_digest,
                    params: json!({
                        "action": self.action,
                        "maintenance_window_id": window,
                        "permission": permission,
                        "readiness_ref": self.readiness_ref,
                    }),
                })
            })
            .collect::<Result<_, ErrorCode>>()?;
        assemble(deadline, stage_ids, stages)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceWindow {
    pub window_id: crate::EnforcementId,
    pub starts_at_unix_us: String,
    pub ends_at_unix_us: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceChannel {
    pub channel_id: String,
    pub node_id: String,
    pub registration_revision: String,
    pub scope_ownership_generation: String,
    pub admission_state: crate::WorldState,
    pub admission_revision: Option<String>,
    pub runtime_revision: Option<String>,
    pub ready: bool,
    pub active_sessions: u32,
    pub reconnecting_sessions: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MaintenanceStageKind {
    CloseAdmission,
    OpenAdmission,
    Drain,
    Save,
    Restart,
    VerifyReadiness,
}

impl MaintenanceStageKind {
    /// Wire spelling, also the last part of the stage operation.
    pub const fn name(self) -> &'static str {
        match self {
            Self::CloseAdmission => "close_admission",
            Self::OpenAdmission => "open_admission",
            Self::Drain => "drain",
            Self::Save => "save",
            Self::Restart => "restart",
            Self::VerifyReadiness => "verify_readiness",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceStage {
    pub stage: MaintenanceStageKind,
    pub permission: String,
    pub deadline_unix_us: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaintenancePlan {
    pub action: MaintenanceAction,
    pub window: MaintenanceWindow,
    pub world_id: String,
    pub node_id: String,
    pub build_revision: String,
    pub channels: Vec<MaintenanceChannel>,
    pub stages: Vec<MaintenanceStage>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MaintenanceResult {
    Preview {
        plan: MaintenancePlan,
    },
    Admitted {
        maintenance_job_id: String,
        plan_digest: String,
        world_id: String,
        node_id: String,
        window: MaintenanceWindow,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        EffectPreview, NodeCommand, Operation, PreviewImpact, Request, Response, WireError,
    };
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use std::{fs, path::Path};

    #[test]
    fn gpo_1_maintenance_catalog_schemas_and_signed_fixtures() -> Result<(), WireError> {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-control/v1");
        for (name, schema) in crate::schemas()? {
            let path = root.join(name);
            if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_some() {
                fs::write(&path, &schema)?;
            }
            assert_eq!(fs::read_to_string(&path)?, schema, "{path:?}");
        }

        let fixture: serde_json::Value = serde_json::from_slice(&fs::read(
            root.join("fixtures/gpo-1/world-maintenance-control.v1.json"),
        )?)?;
        let key_text = fixture["public_key"]
            .as_str()
            .ok_or("missing fixture key")?;
        let key_bytes: [u8; 32] = URL_SAFE_NO_PAD
            .decode(key_text)?
            .try_into()
            .map_err(|_| "invalid fixture key length")?;
        let key = ed25519_dalek::VerifyingKey::from_bytes(&key_bytes)?;
        let preview: Request = serde_json::from_value(fixture["preview_request"].clone())?;
        let execution: Request = serde_json::from_value(fixture["execution_request"].clone())?;
        for request in [&preview, &execution] {
            crate::verify_signature(request, &request.signature, &key)?;
            assert!(matches!(
                NodeCommand::decode(request).map_err(|code| format!("{code:?}"))?,
                NodeCommand::WorldMaintenanceControl(_)
            ));
        }
        for result in ["preview_response", "admission_response"] {
            Operation::WorldMaintenanceControl.validate_result(&fixture[result]["result"])?;
            let response: Response = serde_json::from_value(fixture[result].clone())?;
            crate::verify_signature(&response, &response.signature, &key)?;
        }

        let plan: MaintenancePlan =
            serde_json::from_value(fixture["preview_response"]["result"]["plan"].clone())?;
        let canonical = EffectPreview::new(&preview, PreviewImpact::WorldMaintenance { plan })?;
        assert_eq!(
            serde_json::to_value(&canonical)?,
            fixture["preview_artifact"]
        );
        assert_eq!(
            canonical.digest()?,
            fixture["preview_response"]["dry_run_preview"]["digest"]
        );
        canonical
            .require_match(&execution)
            .map_err(|code| format!("{code:?}"))?;

        for refusal in fixture["refusals"]
            .as_array()
            .ok_or("missing fixture refusals")?
        {
            let response: Response = serde_json::from_value(refusal.clone())?;
            assert!(response.error.is_some());
            assert!(response.result.is_none());
            crate::verify_signature(&response, &response.signature, &key)?;
        }
        Ok(())
    }
}
