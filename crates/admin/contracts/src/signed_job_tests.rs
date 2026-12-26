//! Signed vectors for the commands that bind a deferred job plan.
//! `UPDATE_ADMIN_GOLDENS=1` rewrites them from the public test key below.
use crate::{
    BroadcastAudience, BroadcastPreview, BroadcastPublishParams, BroadcastRisk, BroadcastSchedule,
    BroadcastScope, EffectJobPlan, EffectPreview, EnforcementId, ErrorCode, MaintenanceAction,
    MaintenanceParams, MaintenancePlan, MaintenanceStageKind, NodeCommand, PreviewImpact, Request,
    WireError, digest, parse_json, sign, signed_bytes, verify_signature,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{SigningKey, VerifyingKey};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

type Planner = fn(&Request) -> Result<Option<EffectJobPlan>, ErrorCode>;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/contracts/admin-control/v1/fixtures")
}

fn read(path: &str) -> Result<Value, WireError> {
    Ok(parse_json(&fs::read(root().join(path))?)?)
}

/// Public test vector key. It signs fixtures only.
fn key() -> SigningKey {
    SigningKey::from_bytes(&[0x47; 32])
}

fn stage_ids(count: usize) -> Vec<String> {
    (1..=count)
        .map(|n| format!("019b20b0-5ff0-7000-8000-0000000003{n:02x}"))
        .collect()
}

fn stage_ids_of(request: &Request) -> Result<Vec<EnforcementId>, WireError> {
    Ok(serde_json::from_value(request.params["stage_ids"].clone())?)
}

fn broadcast_params(request: &Request) -> Result<BroadcastPublishParams, ErrorCode> {
    match NodeCommand::decode(request)? {
        NodeCommand::WorldBroadcastPublish(params) => Ok(params),
        _ => Err(ErrorCode::AdmUnknownOperation),
    }
}

fn maintenance_params(request: &Request) -> Result<MaintenanceParams, ErrorCode> {
    match NodeCommand::decode(request)? {
        NodeCommand::WorldMaintenanceControl(params) => Ok(params),
        _ => Err(ErrorCode::AdmUnknownOperation),
    }
}

fn broadcast_scope(request: &Request) -> Result<BroadcastScope, ErrorCode> {
    let params = broadcast_params(request)?;
    let channels = match &params.audience {
        BroadcastAudience::Channel { channel_id } => vec![channel_id.clone()],
        BroadcastAudience::World {} => serde_json::from_value(json!([
            "019b20b0-5ff0-7000-8000-000000000002",
            "019b20b0-5ff0-7000-8000-000000000042",
        ]))
        .map_err(|_| ErrorCode::AdmInternal)?,
    };
    let whole = matches!(params.audience, BroadcastAudience::World {});
    Ok(BroadcastScope {
        world_id: serde_json::from_value(json!(request.target.world_id))
            .map_err(|_| ErrorCode::AdmInternal)?,
        channel_ids: channels,
        reaches_whole_world: whole,
        effective_risk: if whole {
            BroadcastRisk::R4
        } else {
            BroadcastRisk::R3
        },
        topology_revision: params.expected_topology_revision,
    })
}

fn plan_broadcast(request: &Request) -> Result<Option<EffectJobPlan>, ErrorCode> {
    broadcast_params(request)?.signed_job_plan(request, &broadcast_scope(request)?)
}

fn maintenance_plan(action: MaintenanceAction) -> Result<MaintenancePlan, ErrorCode> {
    let fixture =
        read("gpo-1/world-maintenance-control.v1.json").map_err(|_| ErrorCode::AdmInternal)?;
    let mut plan: MaintenancePlan =
        serde_json::from_value(fixture["preview_response"]["result"]["plan"].clone())
            .map_err(|_| ErrorCode::AdmInternal)?;
    plan.action = action;
    plan.stages = action
        .stages()
        .iter()
        .map(|&(stage, permission)| crate::MaintenanceStage {
            stage,
            permission: permission.into(),
            deadline_unix_us: plan.window.ends_at_unix_us.clone(),
        })
        .collect();
    Ok(plan)
}

fn plan_maintenance(request: &Request) -> Result<Option<EffectJobPlan>, ErrorCode> {
    let params = maintenance_params(request)?;
    let plan = maintenance_plan(params.action)?;
    params.signed_job_plan(request, &plan.window)
}

fn broadcast_preview(request: &Request) -> Result<(Value, String), WireError> {
    let code = |code: ErrorCode| format!("{code:?}");
    let params = broadcast_params(request).map_err(code)?;
    let rendered_message = request.params["message"]["text"]
        .as_str()
        .ok_or("text message")?
        .to_owned();
    let preview = BroadcastPreview {
        scope: broadcast_scope(request).map_err(code)?,
        schedule: BroadcastSchedule {
            starts_at: params.starts_at.clone(),
            broadcast_expires_at: params.broadcast_expires_at.clone(),
        },
        locale: params.locale.clone(),
        template: None,
        message_digest: digest(&rendered_message)?,
        rendered_message,
        plan_digest: params.plan_digest.clone(),
    };
    let reason = request.reason.as_ref().ok_or("reason")?;
    let digest = preview.intent_digest(request, reason, &params.audience, &params.message)?;
    Ok((serde_json::to_value(preview)?, digest))
}

fn maintenance_preview(request: &Request) -> Result<(Value, String), WireError> {
    let action = maintenance_params(request)
        .map_err(|code| format!("{code:?}"))?
        .action;
    let plan = maintenance_plan(action).map_err(|code| format!("{code:?}"))?;
    let preview = EffectPreview::new(request, PreviewImpact::WorldMaintenance { plan })?;
    let digest = preview.digest()?;
    Ok((serde_json::to_value(preview)?, digest))
}

/// Complete the plan digest the way a signer does: build the plan Game would
/// build, digest it and put the digest into the signed parameters.
fn with_plan_digest(mut request: Request, stages: Planner) -> Result<Request, WireError> {
    request.params["plan_digest"] = json!("A".repeat(43));
    // The probe is refused as stale; `expected_plan` returns the plan itself.
    assert!(matches!(stages(&request), Err(ErrorCode::AdmPreviewStale)));
    request.params["plan_digest"] = json!(expected_plan(&request)?.digest()?);
    Ok(request)
}

fn expected_plan(request: &Request) -> Result<EffectJobPlan, WireError> {
    let code = |code: ErrorCode| format!("{code:?}");
    let ids = stage_ids_of(request)?;
    let expires = request.params["plan_expires_at"]
        .as_str()
        .ok_or("plan expiry")?;
    let plan = if request.operation == "world.broadcast.publish" {
        let scope = broadcast_scope(request).map_err(code)?;
        BroadcastPublishParams::job_plan(&ids, expires, &scope)
    } else {
        maintenance_params(request)
            .map_err(code)?
            .job_plan(&ids, expires, &request.target)
    };
    Ok(plan.map_err(code)?)
}

type Preview = fn(&Request) -> Result<(Value, String), WireError>;

fn vector(mut dry: Request, plan: Planner, preview: Preview) -> Result<Value, WireError> {
    dry.signer_key_id = "gpo-job-plan-vector-ed25519".into();
    dry.dry_run = true;
    dry = with_plan_digest(dry, plan)?;
    dry.signature = sign(&dry, &key())?;
    let (preview, preview_digest) = preview(&dry)?;
    let planned = expected_plan(&dry)?;
    let mut execute = dry.clone();
    execute.dry_run = false;
    execute.admin_operation_id = planned.job_id.clone();
    execute.request_id = "019b20b0-5ff0-7000-8000-0000000003f1".into();
    execute.nonce = "EBESExQVFhcYGRobHB0eIA".into();
    execute.params["preview_digest"] = json!(preview_digest);
    execute.signature = sign(&execute, &key())?;
    Ok(json!({
        "trusted_signers": [{
            "key_id": dry.signer_key_id,
            "public_key": URL_SAFE_NO_PAD.encode(key().verifying_key().to_bytes()),
        }],
        "canonical_signed_utf8": {
            "preview_request": String::from_utf8(signed_bytes(&dry)?)?,
            "execution_request": String::from_utf8(signed_bytes(&execute)?)?,
        },
        "preview_request": dry,
        "preview": preview,
        "plan": planned,
        "execution_request": execute,
    }))
}

fn check_vector(
    path: &str,
    dry: Request,
    plan: Planner,
    preview: Preview,
) -> Result<(Request, Request), WireError> {
    let expected = vector(dry, plan, preview)?;
    if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_some() {
        let mut bytes = serde_json::to_vec_pretty(&expected)?;
        bytes.push(b'\n');
        fs::write(root().join(path), bytes)?;
    }
    let stored = read(path)?;
    assert_eq!(stored, expected);
    let public: [u8; 32] = URL_SAFE_NO_PAD
        .decode(
            stored["trusted_signers"][0]["public_key"]
                .as_str()
                .ok_or("vector key")?,
        )?
        .try_into()
        .map_err(|_| "vector key length")?;
    let public = VerifyingKey::from_bytes(&public)?;
    let mut requests = Vec::new();
    for name in ["preview_request", "execution_request"] {
        let request: Request = serde_json::from_value(stored[name].clone())?;
        verify_signature(&request, &request.signature, &public)?;
        let planned = plan(&request)
            .map_err(|code| format!("{name}: {code:?}"))?
            .ok_or("signed plan")?;
        assert_eq!(serde_json::to_value(&planned)?, stored["plan"]);
        assert_eq!(planned.digest()?, request.params["plan_digest"]);
        requests.push(request);
    }
    let execute = requests.pop().ok_or("execution request")?;
    let dry = requests.pop().ok_or("preview request")?;
    assert_eq!(execute.admin_operation_id, stored["plan"]["job_id"]);
    assert_ne!(dry.admin_operation_id, execute.admin_operation_id);
    Ok((dry, execute))
}

fn broadcast_request() -> Result<Request, WireError> {
    let mut request: Request = serde_json::from_value(read("gpo-2/preview-request.json")?)?;
    request.risk_class = crate::RiskClass::R4;
    request.params["audience"] = json!({"kind": "WORLD"});
    request.params["plan_expires_at"] = request.params["broadcast_expires_at"].clone();
    request.params["stage_ids"] = json!(stage_ids(2));
    Ok(request)
}

fn maintenance_request() -> Result<Request, WireError> {
    let fixture = read("gpo-1/world-maintenance-control.v1.json")?;
    let mut request: Request = serde_json::from_value(fixture["preview_request"].clone())?;
    request.actor.permission = MaintenanceAction::Restart.permission().into();
    request.target.node_id = Some("2a020304-0506-7008-800a-0b0c0d0e0f2b".into());
    request.params["action"] = json!("RESTART");
    request.params["plan_expires_at"] = json!("2099-01-01T01:00:00Z");
    request.params["stage_ids"] = json!(stage_ids(5));
    Ok(request)
}

/// Every way to separate a command from its plan ends in one closed refusal.
fn refusals(dry: &Request, execute: &Request, plan: Planner) {
    let refused = |change: &dyn Fn(&mut Request), code: ErrorCode| {
        for base in [dry, execute] {
            let mut request = base.clone();
            change(&mut request);
            assert_eq!(plan(&request).err(), Some(code), "{:?}", request.params);
        }
    };
    for member in ["plan_expires_at", "stage_ids", "plan_digest"] {
        refused(
            &|r| r.params[member] = Value::Null,
            ErrorCode::AdmInvalidParams,
        );
    }
    refused(
        &|r| r.params["plan_digest"] = json!("A".repeat(43)),
        ErrorCode::AdmPreviewStale,
    );
    refused(
        &|r| r.params["plan_digest"] = json!("short"),
        ErrorCode::AdmInvalidParams,
    );
    refused(
        &|r| r.params["stage_ids"][1] = r.params["stage_ids"][0].clone(),
        ErrorCode::AdmInvalidParams,
    );
    refused(
        &|r| r.params["stage_ids"] = json!([]),
        ErrorCode::AdmInvalidParams,
    );
    refused(
        &|r| r.params["stage_ids"] = json!(stage_ids(1)),
        ErrorCode::AdmPreviewStale,
    );
    refused(
        &|r| r.params["plan_expires_at"] = json!("2020-01-01T00:00:00Z"),
        ErrorCode::AdmInvalidParams,
    );
    // The dry run may not use the job's ID, and the execution must.
    refused(&|r| r.dry_run = !r.dry_run, ErrorCode::AdmInvalidParams);

    let mut discovery = dry.clone();
    for member in ["plan_expires_at", "stage_ids", "plan_digest"] {
        discovery.params[member] = Value::Null;
    }
    assert!(matches!(plan(&discovery), Ok(None)));
    discovery.dry_run = false;
    assert_eq!(plan(&discovery).err(), Some(ErrorCode::AdmInvalidParams));
}

#[test]
fn broadcast_execution_binds_one_signed_stage_for_each_channel() -> Result<(), WireError> {
    let (dry, execute) = check_vector(
        "gpo-2/publish-job-plan.json",
        broadcast_request()?,
        plan_broadcast,
        broadcast_preview,
    )?;
    refusals(&dry, &execute, plan_broadcast);

    let plan = expected_plan(&dry)?;
    assert_eq!(
        plan.stages
            .iter()
            .map(|stage| stage.targets[0]["channel_id"].clone())
            .collect::<Vec<_>>(),
        [
            json!("019b20b0-5ff0-7000-8000-000000000002"),
            json!("019b20b0-5ff0-7000-8000-000000000042"),
        ]
    );
    // The approved preview digest covers the plan.
    let mut other = dry.clone();
    other.params["plan_digest"] = json!("A".repeat(43));
    assert_ne!(broadcast_preview(&dry)?.1, broadcast_preview(&other)?.1);

    let mut scope = broadcast_scope(&dry).map_err(|code| format!("{code:?}"))?;
    scope.channel_ids = vec![scope.channel_ids[0].clone(); crate::MAX_JOB_STAGES + 1];
    let params = broadcast_params(&dry).map_err(|code| format!("{code:?}"))?;
    assert_eq!(
        params.signed_job_plan(&dry, &scope).err(),
        Some(ErrorCode::AdmLimitExceeded)
    );
    Ok(())
}

#[test]
fn maintenance_execution_binds_the_signed_stages_of_its_action() -> Result<(), WireError> {
    let (dry, execute) = check_vector(
        "gpo-1/world-maintenance-job-plan.v1.json",
        maintenance_request()?,
        plan_maintenance,
        maintenance_preview,
    )?;
    refusals(&dry, &execute, plan_maintenance);

    // After the window's end.
    let mut late = dry.clone();
    late.params["plan_expires_at"] = json!("2099-01-02T00:00:01Z");
    assert_eq!(
        plan_maintenance(&late).err(),
        Some(ErrorCode::AdmInvalidParams)
    );

    // Only the first stage depends on the revision and epoch the job moves.
    let first = expected_plan(&dry)?;
    let mut moved = dry.clone();
    moved.params["expected_runtime_revision"] = json!("2");
    let moved = expected_plan(&moved)?;
    for (index, (a, b)) in first.stages.iter().zip(&moved.stages).enumerate() {
        assert_eq!(
            a.expected_revision_digest == b.expected_revision_digest,
            index > 0
        );
    }
    Ok(())
}

#[test]
fn maintenance_stage_names_match_their_wire_spelling() -> Result<(), WireError> {
    use MaintenanceStageKind as K;
    for kind in [
        K::CloseAdmission,
        K::OpenAdmission,
        K::Drain,
        K::Save,
        K::Restart,
        K::VerifyReadiness,
    ] {
        assert_eq!(serde_json::to_value(kind)?, kind.name());
    }
    Ok(())
}
