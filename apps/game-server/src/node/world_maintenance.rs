//! The Game maintenance preview and admission owner for the node admin socket.
use super::{E, Reply, Scope, bind_effect_preview, read_error, refused, uuid_text, write_error};
use oteryn_admin_contracts::{
    Effect, MaintenanceAction, MaintenanceChannel, MaintenanceParams, MaintenancePlan,
    MaintenanceResult, MaintenanceStage, MaintenanceStageKind, MaintenanceWindow, NodeResult,
    Preview, PreviewImpact, Request, WorldState, digest,
};
use oteryn_gameplay_durability::admin_effects::{AuthorityError, authorize_effect};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgConnection;

#[derive(Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
enum Impact {
    Snapshot {
        world_id: String,
        node_id: Option<String>,
        window: MaintenanceWindow,
        channels: Vec<Channel>,
    },
    NotIssued {
        code: E,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Channel {
    outcome: String,
    scope: ChannelScope,
    game_admission: Admission,
    runtime: Option<Runtime>,
    resident_sessions: Residents,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChannelScope {
    world_id: String,
    channel_id: String,
    node_id: String,
    registration_revision: String,
    scope_ownership_generation: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Admission {
    state: WorldState,
    revision: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Runtime {
    publication_revision: String,
    ready: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Residents {
    active: u32,
    reconnecting: u32,
}

pub(super) async fn prepare(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    request: &Request,
    request_json: &Value,
    params: MaintenanceParams,
    canonical_attempt: bool,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    validate_request(request, &params, canonical_attempt)?;
    let mismatch = if request.dry_run {
        E::AdmPreconditionFailed
    } else {
        E::AdmPreviewStale
    };
    let plan = resolve_plan(tx, scope, &params, mismatch).await?;
    let authorization_targets = targets(request, &plan)?;
    if request.dry_run {
        authorize(tx, request_json, &authorization_targets).await?;
        let preview_digest = bind_effect_preview(
            tx,
            request,
            PreviewImpact::WorldMaintenance { plan: plan.clone() },
        )
        .await?;
        let effects = plan
            .channels
            .iter()
            .map(|channel| Effect {
                aggregate: "maintenance_channel".into(),
                id: channel.channel_id.clone(),
                before_revision: channel.runtime_revision.clone(),
                after_revision: None,
            })
            .collect();
        return Ok((
            NodeResult::WorldMaintenanceControl(MaintenanceResult::Preview { plan }),
            Some(Preview {
                effects,
                digest: preview_digest,
            }),
        ));
    }

    bind_effect_preview(
        tx,
        request,
        PreviewImpact::WorldMaintenance { plan: plan.clone() },
    )
    .await?;
    admit(tx, request_json, &authorization_targets, plan).await
}

fn validate_request(
    request: &Request,
    params: &MaintenanceParams,
    canonical_attempt: bool,
) -> Result<(), Reply> {
    if !canonical_attempt || request.actor.permission != params.action.permission() {
        return Err(refused(E::AdmForbidden));
    }
    if request
        .reason
        .as_ref()
        .and_then(|reason| reason.ticket_ref.as_deref())
        .is_none_or(|ticket| ticket.trim().is_empty())
    {
        return Err(refused(E::AdmControlMissing));
    }
    if params.expected_runtime_revision.is_empty()
        || params.expected_build_revision.is_empty()
        || params
            .expected_owner_epoch
            .parse::<u64>()
            .ok()
            .filter(|epoch| *epoch > 0)
            .is_none_or(|epoch| params.expected_owner_epoch != epoch.to_string())
        || (matches!(
            params.action,
            MaintenanceAction::Drain | MaintenanceAction::Restart
        ) && request.target.node_id.is_none())
        || (params.action == MaintenanceAction::ExitMaintenance
            && params.readiness_ref.as_deref().is_none_or(str::is_empty))
    {
        return Err(refused(E::AdmInvalidParams));
    }
    Ok(())
}

async fn resolve_plan(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    params: &MaintenanceParams,
    mismatch: E,
) -> Result<MaintenancePlan, Reply> {
    let node = uuid_text(scope.registration.node_id().as_bytes());
    let owner_revision = scope.registration.registration_revision().to_string();
    let build = oteryn_error_codes::build_id(env!("CARGO_PKG_VERSION"));
    if params.expected_build_revision != build
        || params.expected_owner_epoch != scope.generation.to_string()
    {
        return Err(refused(mismatch));
    }

    // Freeze topology across the cohort read and job admission. The shared
    // admission-relation fence is already held by the node socket.
    sqlx::query("SELECT public.game_lock_maintenance_topology_v1()")
        .execute(&mut *tx)
        .await
        .map_err(read_error)?;
    // World admission is a World-wide effect. Resolve all assigned Channels
    // even when the signed action also identifies the owning node.
    let impact: Value = sqlx::query_scalar(
        "SELECT public.game_maintenance_scope_impact_v1($1::text::uuid,$2::text::uuid,NULL)",
    )
    .bind(params.maintenance_window_id.as_str())
    .bind(&scope.world)
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    let (window, observed) = match serde_json::from_value(impact).map_err(|_| Reply::ReadFailed)? {
        Impact::Snapshot {
            world_id,
            node_id: None,
            window,
            channels,
        } if world_id == scope.world => (window, channels),
        Impact::Snapshot { .. } => return Err(Reply::ReadFailed),
        Impact::NotIssued { code } => return Err(refused(code)),
    };

    let mut channels = Vec::with_capacity(observed.len());
    for channel in observed {
        let binding = channel.scope;
        if channel.outcome != "snapshot" || binding.world_id != scope.world {
            return Err(Reply::ReadFailed);
        }
        if binding.node_id != node || binding.registration_revision != owner_revision {
            return Err(refused(mismatch));
        }
        let ready = channel.runtime.as_ref().is_some_and(|guard| guard.ready);
        channels.push(MaintenanceChannel {
            channel_id: binding.channel_id,
            node_id: binding.node_id,
            registration_revision: binding.registration_revision,
            scope_ownership_generation: binding.scope_ownership_generation,
            admission_state: channel.game_admission.state,
            admission_revision: channel.game_admission.revision,
            runtime_revision: channel.runtime.map(|guard| guard.publication_revision),
            ready,
            active_sessions: channel.resident_sessions.active,
            reconnecting_sessions: channel.resident_sessions.reconnecting,
        });
    }

    if !channels.iter().any(|channel| {
        channel.channel_id == scope.channel
            && channel.runtime_revision.as_deref()
                == Some(params.expected_runtime_revision.as_str())
    }) {
        return Err(refused(mismatch));
    }
    if params.action == MaintenanceAction::ExitMaintenance
        && channels.iter().any(|channel| !channel.ready)
    {
        return Err(refused(mismatch));
    }
    if let Some(expected_readiness) = &params.readiness_ref {
        let ref_matches: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_durability_admission_runtime_guards
                WHERE scope_key=game_admin_session_assignment_key($1::text::uuid,$2::text::uuid,NULL,NULL)
                  AND ownership_generation=$3::text::numeric AND ready AND decision_identity=$4)",
        )
        .bind(&scope.world)
        .bind(&scope.channel)
        .bind(scope.generation.to_string())
        .bind(expected_readiness)
        .fetch_one(tx).await.map_err(read_error)?;
        if !ref_matches {
            return Err(refused(mismatch));
        }
    }

    let stages = stages(params.action, &window.ends_at_unix_us);
    Ok(MaintenancePlan {
        action: params.action,
        window,
        world_id: scope.world.clone(),
        node_id: node,
        build_revision: build,
        channels,
        stages,
    })
}

fn stages(action: MaintenanceAction, deadline: &str) -> Vec<MaintenanceStage> {
    use MaintenanceStageKind as K;
    let requested = action.permission();
    let drain = MaintenanceAction::Drain.permission();
    let stages: &[(K, &str)] = match action {
        MaintenanceAction::EnterMaintenance => &[(K::CloseAdmission, requested)],
        MaintenanceAction::ExitMaintenance => &[
            (K::VerifyReadiness, requested),
            (K::OpenAdmission, requested),
        ],
        MaintenanceAction::Drain => &[(K::CloseAdmission, drain), (K::Drain, drain)],
        MaintenanceAction::Restart => &[
            (K::CloseAdmission, drain),
            (K::Drain, drain),
            (K::Save, requested),
            (K::Restart, requested),
            (K::VerifyReadiness, requested),
        ],
    };
    stages
        .iter()
        .map(|&(stage, permission)| MaintenanceStage {
            stage,
            permission: permission.into(),
            deadline_unix_us: deadline.into(),
        })
        .collect()
}

fn targets(request: &Request, plan: &MaintenancePlan) -> Result<Vec<Value>, Reply> {
    // Include the signed World/Node scope and every affected Channel scope.
    if plan.channels.len() >= 64 {
        return Err(refused(E::AdmLimitExceeded));
    }
    let target = serde_json::to_value(&request.target).map_err(|_| refused(E::AdmInternal))?;
    let mut targets = vec![target.clone()];
    for channel in &plan.channels {
        let mut target = target.clone();
        target["node_id"] = Value::String(channel.node_id.clone());
        target["channel_id"] = Value::String(channel.channel_id.clone());
        targets.push(target);
    }
    Ok(targets)
}

async fn authorize(tx: &mut PgConnection, request: &Value, targets: &[Value]) -> Result<(), Reply> {
    authorize_effect(tx, request, targets)
        .await
        .map_err(|error| match error {
            AuthorityError::Forbidden => refused(E::AdmForbidden),
            AuthorityError::Expired => refused(E::AdmExpired),
            AuthorityError::Database(error) => read_error(error),
        })
}

async fn admit(
    tx: &mut PgConnection,
    request: &Value,
    targets: &[Value],
    plan: MaintenancePlan,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let plan_digest = digest(&plan).map_err(|_| refused(E::AdmInternal))?;
    let (status, job_id): (String, Option<String>) = sqlx::query_as(
        "SELECT status,job_id::text FROM public.game_admit_maintenance_job_v1($1,$2,$3,$4)",
    )
    .bind(sqlx::types::Json(request))
    .bind(sqlx::types::Json(targets))
    .bind(sqlx::types::Json(&plan))
    .bind(&plan_digest)
    .fetch_one(tx)
    .await
    .map_err(write_error)?;
    if status != "admitted" {
        let code = serde_json::from_value(Value::String(status)).map_err(|_| Reply::ReadFailed)?;
        return Err(refused(code));
    }
    let maintenance_job_id = job_id.ok_or(Reply::ReadFailed)?;
    Ok((
        NodeResult::WorldMaintenanceControl(MaintenanceResult::Admitted {
            maintenance_job_id,
            plan_digest,
            world_id: plan.world_id,
            node_id: plan.node_id,
            window: plan.window,
        }),
        None,
    ))
}

#[cfg(test)]
mod tests {
    use super::{MaintenanceAction, stages};

    #[test]
    fn gpo_1_preview_freezes_each_actions_stage_order_grants_and_deadline()
    -> Result<(), serde_json::Error> {
        let maintenance = "game.world.maintenance.set";
        let drain = "game.world.drain";
        let restart = "game.world.restart";
        let deadline = "4102444800000000";
        let expected: &[(MaintenanceAction, &[(&str, &str)])] = &[
            (
                MaintenanceAction::EnterMaintenance,
                &[("close_admission", maintenance)],
            ),
            (
                MaintenanceAction::ExitMaintenance,
                &[
                    ("verify_readiness", maintenance),
                    ("open_admission", maintenance),
                ],
            ),
            (
                MaintenanceAction::Drain,
                &[("close_admission", drain), ("drain", drain)],
            ),
            (
                MaintenanceAction::Restart,
                &[
                    ("close_admission", drain),
                    ("drain", drain),
                    ("save", restart),
                    ("restart", restart),
                    ("verify_readiness", restart),
                ],
            ),
        ];
        for (action, expected_stages) in expected {
            let plan = stages(*action, deadline);
            assert_eq!(plan.len(), expected_stages.len(), "{action:?}");
            for (stage, (kind, permission)) in plan.iter().zip(*expected_stages) {
                assert_eq!(serde_json::to_value(stage.stage)?, *kind, "{action:?}");
                assert_eq!(stage.permission, *permission, "{action:?}");
                assert_eq!(stage.deadline_unix_us, deadline, "{action:?}");
            }
        }
        Ok(())
    }
}
