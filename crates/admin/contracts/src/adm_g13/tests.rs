use super::*;
use crate::{Response, Status, digest, parse_json, verify_signature};
use ed25519_dalek::VerifyingKey;
use serde_json::json;
use std::{fs, path::Path};

const TRIGGER: &[u8] = include_bytes!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g13/world.raid.trigger.json"
);
const SCHEDULE: &[u8] = include_bytes!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g13/world.raid.schedule.json"
);
const SPAWN: &[u8] = include_bytes!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g13/world.spawn.creature.json"
);

fn fixture(bytes: &[u8]) -> Result<(Request, serde_json::Value), WireError> {
    let vector = parse_json(bytes)?;
    let request = check_request_signature(&vector, &vector["request"])?;
    Ok((request, vector["response"]["result"].clone()))
}

fn key(vector: &Value, field: &str) -> Result<VerifyingKey, WireError> {
    let encoded = vector[field].as_str().ok_or("missing vector public key")?;
    let bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(encoded)?
        .try_into()
        .map_err(|_| "invalid vector key length")?;
    Ok(VerifyingKey::from_bytes(&bytes)?)
}

fn check_request_signature(vector: &Value, value: &Value) -> Result<Request, WireError> {
    let request: Request = serde_json::from_value(value.clone())?;
    let signer = key(vector, "request_public_key")?;
    verify_signature(&request, &request.signature, &signer)?;
    Ok(request)
}

fn check_response(vector: &Value, request: &Request, body: &Value) -> Result<Response, WireError> {
    let signer = key(vector, "result_public_key")?;
    let signature = body["signature"]
        .as_str()
        .ok_or("missing result signature")?;
    verify_signature(body, signature, &signer)?;

    // Validate the frozen envelope independently of the candidate result body.
    let mut envelope = body.clone();
    envelope["result"] = Value::Null;
    let response: Response = serde_json::from_value(envelope)?;
    assert_eq!(response.request_id, request.request_id);
    assert_eq!(response.admin_operation_id, request.admin_operation_id);
    assert!(response.completed_at.is_some());
    assert!(response.progress.is_none());
    Ok(response)
}

fn decode(request: &Request) -> Result<Command, WireError> {
    Command::decode(request).map_err(|code| format!("unexpected refusal {code:?}").into())
}

#[test]
fn raid_and_spawn_wire_examples_decode_through_public_contract() -> Result<(), WireError> {
    for bytes in [TRIGGER, SCHEDULE, SPAWN] {
        let (request, result) = fixture(bytes)?;
        let command = decode(&request)?;
        command.profile().validate_result(&result)?;
        let vector = parse_json(bytes)?;
        let response = check_response(&vector, &request, &vector["response"])?;
        assert_eq!(response.status, Status::Succeeded);
        assert!(response.error.is_none());
        assert!(response.game_ledger_id.is_some());
        assert!(response.dry_run_preview.is_none());
        assert_eq!(command.profile().permission(), request.actor.permission);
        assert_eq!(command.profile().minimum(), request.risk_class);
    }
    Ok(())
}

#[test]
fn raid_and_spawn_wire_rejects_unbound_scope_and_open_objects() -> Result<(), WireError> {
    for bytes in [TRIGGER, SCHEDULE, SPAWN] {
        let (request, mut result) = fixture(bytes)?;
        let profile = decode(&request)?.profile();
        result["unrecognized"] = json!(true);
        assert!(profile.validate_result(&result).is_err());

        let mut changed = request.clone();
        changed.params["world_id"] = json!(request.target.world_id);
        assert!(matches!(
            Command::decode(&changed),
            Err(ErrorCode::AdmInvalidParams)
        ));
        let mut changed = request.clone();
        changed.target.character_id = request.target.world_id.clone();
        assert!(matches!(
            Command::decode(&changed),
            Err(ErrorCode::AdmInvalidParams)
        ));
        let mut changed = request;
        changed.operation_version += 1;
        assert!(matches!(
            Command::decode(&changed),
            Err(ErrorCode::AdmUnknownOperation)
        ));
    }

    let (mut spawn, _) = fixture(SPAWN)?;
    spawn.params["channel_id"] = json!(spawn.target.world_id);
    assert!(matches!(
        Command::decode(&spawn),
        Err(ErrorCode::AdmInvalidParams)
    ));
    Ok(())
}

#[test]
fn raid_and_spawn_wire_enforces_bounds_and_preview_modes() -> Result<(), WireError> {
    for bytes in [TRIGGER, SCHEDULE] {
        let vector = parse_json(bytes)?;
        let (mut request, _) = fixture(bytes)?;
        let preview_request = check_request_signature(&vector, &vector["dry_run"]["request"])?;
        assert!(preview_request.dry_run);
        decode(&preview_request)?;
        assert_ne!(
            preview_request.admin_operation_id,
            request.admin_operation_id
        );
        assert_eq!(preview_request.target, request.target);
        let body = &vector["dry_run"]["response"];
        assert_eq!(body["result"], Value::Null);
        let response = check_response(&vector, &preview_request, body)?;
        assert_eq!(response.status, Status::Succeeded);
        assert!(response.error.is_none());
        assert!(response.game_ledger_id.is_none());
        let preview = response.dry_run_preview.ok_or("missing raid preview")?;
        let mut execution_params = request.params.clone();
        execution_params
            .as_object_mut()
            .ok_or("raid params are not an object")?
            .remove("preview_digest");
        assert_eq!(execution_params, preview_request.params);
        let artifact = &vector["dry_run"]["effect_preview"];
        assert_eq!(artifact["contract"], "oteryn.admin-effect-preview.v1");
        assert_eq!(artifact["operation"], preview_request.operation);
        assert_eq!(
            artifact["operation_version"],
            preview_request.operation_version
        );
        assert_eq!(
            artifact["target"],
            serde_json::to_value(&preview_request.target)?
        );
        // Fixture conformance against the published GPO-0 intent format.
        let intent = digest(&(
            "oteryn.adm-effect-intent.v1",
            &preview_request.operation,
            preview_request.operation_version,
            &preview_request.actor.admin_id,
            &preview_request.actor.permission,
            &preview_request.reason,
            preview_request.risk_class,
            &preview_request.target,
            &preview_request.params,
        ))?;
        assert_eq!(artifact["intent_digest"], intent);
        let kind = if preview_request.operation == "world.raid.trigger" {
            "raid_trigger"
        } else {
            "raid_schedule"
        };
        assert_eq!(artifact["impact"]["kind"], kind);
        assert_eq!(
            artifact["impact"]["raid_key"],
            preview_request.params["raid_key"]
        );
        assert_eq!(
            artifact["impact"]["bundle_digest"],
            preview_request.params["expected_bundle_digest"]
        );
        assert_eq!(
            artifact["impact"]["raid_state_digest"],
            preview_request.params["expected_raid_state_digest"]
        );
        assert_eq!(
            digest(&artifact["impact"]["channels"])?,
            preview_request.params["expected_channel_set_digest"]
        );
        assert_eq!(preview.digest, digest(artifact)?);
        assert_eq!(request.params["preview_digest"], preview.digest);
        request.dry_run = true;
        assert!(matches!(
            Command::decode(&request),
            Err(ErrorCode::AdmInvalidParams)
        ));
        request
            .params
            .as_object_mut()
            .ok_or("raid params are not an object")?
            .remove("preview_digest");
        decode(&request)?;
        request.dry_run = false;
        assert!(matches!(
            Command::decode(&request),
            Err(ErrorCode::AdmControlMissing)
        ));
        request.params["preview_digest"] = json!("arbitrary");
        assert!(matches!(
            Command::decode(&request),
            Err(ErrorCode::AdmInvalidParams)
        ));
    }

    let (request, _) = fixture(SCHEDULE)?;
    for (field, value) in [
        ("start_before_ms", request.params["scheduled_at_ms"].clone()),
        ("start_before_ms", json!(JCS_MAX_MILLIS + 1)),
        ("scheduled_at_ms", json!(0)),
    ] {
        let mut changed = request.clone();
        changed.params[field] = value;
        assert!(matches!(
            Command::decode(&changed),
            Err(ErrorCode::AdmInvalidParams)
        ));
    }

    let (mut spawn, _) = fixture(SPAWN)?;
    for count in [json!(0), json!(-1), json!(1.5), json!("1"), json!(17)] {
        spawn.params["count"] = count;
        assert!(matches!(
            Command::decode(&spawn),
            Err(ErrorCode::AdmInvalidParams)
        ));
    }
    spawn.params["count"] = json!(1);
    spawn.params["position"]["floor"] = json!(7);
    assert!(matches!(
        Command::decode(&spawn),
        Err(ErrorCode::AdmInvalidParams)
    ));
    Ok(())
}

#[test]
fn raid_and_spawn_refusal_examples_keep_the_frozen_response_shape() -> Result<(), WireError> {
    for (bytes, code, status) in [
        (TRIGGER, ErrorCode::AdmPreviewStale, Status::Rejected),
        (SCHEDULE, ErrorCode::AdmExpired, Status::Expired),
        (SPAWN, ErrorCode::AdmPreconditionFailed, Status::Rejected),
    ] {
        let vector = parse_json(bytes)?;
        let (request, _) = fixture(bytes)?;
        let body = &vector["refusal"];
        assert_eq!(body["result"], Value::Null);
        let response = check_response(&vector, &request, body)?;
        let error = response.error.ok_or("missing refusal error")?;
        assert_eq!(
            serde_json::to_value(error.code)?,
            serde_json::to_value(code)?
        );
        assert_eq!(error.retryable, code.retryable());
        assert_eq!(response.status, status);
        assert!(response.dry_run_preview.is_none());
        assert!(response.game_ledger_id.is_none());
    }
    Ok(())
}

#[test]
fn adm_g13_schema_goldens_match_exported_bodies() -> Result<(), WireError> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/contracts/admin-control/v1/fixtures/adm-g13");
    let negotiated = crate::schemas()?;
    for (name, expected) in schemas()? {
        if let Some(published) = negotiated.get(&name) {
            assert_eq!(published, &expected);
        }
        let path = root.join(name);
        if std::env::var_os("UPDATE_ADM_G13_GOLDENS").is_some() {
            fs::write(&path, &expected)?;
        }
        assert_eq!(fs::read_to_string(&path)?, expected, "{}", path.display());
    }
    Ok(())
}

#[test]
fn raid_trigger_is_decoded_by_the_production_node_registry() -> Result<(), WireError> {
    let (request, _) = fixture(TRIGGER)?;
    assert!(crate::NodeCommand::decode(&request).is_ok());
    Ok(())
}

#[test]
fn production_registry_and_deferred_plan_match_all_adm_g13_profiles() -> Result<(), WireError> {
    use crate::{EffectJobPlan, NodeCommand, Operation};
    for (vector, operation) in [
        (SCHEDULE, Operation::WorldRaidSchedule),
        (TRIGGER, Operation::WorldRaidTrigger),
        (SPAWN, Operation::WorldSpawnCreature),
    ] {
        let (request, body) = fixture(vector)?;
        assert!(crate::ACTIVE_NODE_OPERATIONS.contains(&operation));
        NodeCommand::decode(&request).map_err(|error| format!("{error:?}"))?;
        operation.validate_result(&body)?;
    }
    let vector = parse_json(SCHEDULE)?;
    let plan: EffectJobPlan = serde_json::from_value(vector["plan"].clone())?;
    let (request, _) = fixture(SCHEDULE)?;
    let Params::RaidSchedule(params) = decode(&request)?.params else {
        return Err("expected raid schedule".into());
    };
    assert_eq!(plan.job_id, request.admin_operation_id);
    assert_eq!(plan.stages[0].stage_id, params.stage_id.as_str());
    assert_eq!(plan.digest()?, params.plan_digest.as_str());
    assert_eq!(plan.expires_at, params.plan_expires_at);
    let expected = schedule::Revisions {
        bundle_digest: params.expected_bundle_digest.as_str().into(),
        raid_state_digest: params.expected_raid_state_digest.as_str().into(),
        channel_set_digest: params.expected_channel_set_digest.as_str().into(),
    };
    let canonical = schedule::job(&params, plan.stages[0].targets.clone(), &expected)?;
    assert_eq!(serde_json::to_value(canonical)?, vector["plan"]);
    Ok(())
}
