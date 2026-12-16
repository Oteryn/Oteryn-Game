//! Version 1 World maintenance command and the Game's frozen job plan.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
    pub preview_digest: Option<String>,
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
