use crate::bestiary_postgres_harness::{
    Harness, TestResult, configured_admin, debug, register, runtime, scope,
};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentPredecessor, AssignmentRequest, ControlActor,
    OperationKey,
};
use oteryn_admin_contracts::MaintenanceAction;
use serde_json::{Value, json};
use sqlx::Connection;

const FIXTURES: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-1/maintenance-impact.v1.json"
);
const FUNCTION: &str = "public.game_maintenance_channel_impact_v1(uuid,uuid,uuid,numeric,numeric)";

async fn read_impact(h: &Harness, request: &Value) -> TestResult<Value> {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let result = sqlx::query_scalar(
        "SELECT public.game_maintenance_channel_impact_v1(
            $1::text::uuid, $2::text::uuid, $3::text::uuid, $4::text::numeric, $5::text::numeric)",
    )
    .bind(request["world_id"].as_str())
    .bind(request["channel_id"].as_str())
    .bind(request["node_id"].as_str())
    .bind(request["registration_revision"].as_str())
    .bind(request["scope_ownership_generation"].as_str())
    .fetch_one(&mut *tx)
    .await?;
    tx.rollback().await?;
    Ok(result)
}

#[test]
fn gpo_1_impact_is_opt_in_and_observes_current_channel_and_resident_sessions() -> TestResult {
    run_case("gpo_1_impact", |h| {
        Box::pin(async move {
            for role in [
                "oteryn_game_runtime",
                "oteryn_game_admin_agent",
                "oteryn_game_admin_read",
                "oteryn_game_control",
            ] {
                let enabled: bool =
                    sqlx::query_scalar("SELECT has_function_privilege($1,$2,'EXECUTE')")
                        .bind(role)
                        .bind(FUNCTION)
                        .fetch_one(&h.pool)
                        .await?;
                assert!(!enabled, "{role}");
            }

            let fixtures: Value = serde_json::from_str(FIXTURES)?;
            let request = &fixtures["request"];
            let denied = read_impact(h, request)
                .await
                .err()
                .ok_or("Game runtime could invoke maintenance impact without an opt-in grant")?;
            assert_eq!(
                denied
                    .downcast_ref::<sqlx::Error>()
                    .and_then(sqlx::Error::as_database_error)
                    .and_then(|error| error.code())
                    .as_deref(),
                Some("42501")
            );

            enable(h).await?;
            assert_eq!(read_impact(h, request).await?, fixtures["snapshot"]);

            sqlx::query("INSERT INTO public.admin_world_admission VALUES ($1::text::uuid,'maintenance',uuidv7())")
                .bind(request["world_id"].as_str())
                .execute(&h.pool)
                .await?;
            let impact = read_impact(h, request).await?;
            assert_eq!(impact["game_admission"]["state"], "maintenance");
            assert_eq!(impact["runtime"], fixtures["snapshot"]["runtime"]);
            assert_eq!(
                impact["resident_sessions"],
                fixtures["snapshot"]["resident_sessions"]
            );
            Ok(())
        })
    })
}

#[test]
fn gpo_1_impact_refuses_wrong_world_channel_registration_or_generation() -> TestResult {
    run_case("gpo_1_impact_fence", |h| {
        Box::pin(async move {
            enable(h).await?;
            let fixtures: Value = serde_json::from_str(FIXTURES)?;
            let request = &fixtures["request"];
            for refusal in fixtures["refusals"]
                .as_array()
                .ok_or("missing refusal vectors")?
            {
                let mut changed = request.clone();
                let field = refusal["field"].as_str().ok_or("missing changed field")?;
                assert_ne!(changed[field], refusal["value"], "{field}");
                changed[field] = refusal["value"].clone();
                assert_eq!(
                    read_impact(h, &changed).await?,
                    refusal["result"],
                    "{field}"
                );
            }
            Ok(())
        })
    })
}

#[test]
fn gpo_1_impact_rechecks_custody_after_replacement_and_preserves_withdrawal() -> TestResult {
    run_case("gpo_1_impact_replacement", |h| {
        Box::pin(async move {
            enable(h).await?;
            let fixtures: Value = serde_json::from_str(FIXTURES)?;
            let request = &fixtures["request"];
            let before = read_impact(h, request).await?;
            assert_eq!(before, fixtures["snapshot"]);

            let scope = scope()?;
            let current = h
                .root
                .read_runtime_scope_assignment(scope)
                .await
                .map_err(debug)?
                .ok_or("test Channel has no assignment")?;
            let runtime_revision = before["runtime"]["publication_revision"]
                .as_str()
                .ok_or("test Channel has no runtime publication")?
                .parse()?;
            let successor = register(&h.root, 2).await?;
            let result = h
                .writer
                .submit(&AssignmentRequest {
                    actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                    operation_key: OperationKey::from_bytes([8; 32]),
                    command: AssignmentCommand::Replace {
                        scope,
                        predecessor: AssignmentPredecessor {
                            ownership_generation: current.ownership_generation,
                            source_revision: current.source_revision,
                            runtime_guard_publication_revision: Some(runtime_revision),
                        },
                        target: successor.fact(),
                    },
                })
                .await
                .map_err(debug)?;
            let AssignmentOutcome::Committed(replacement) = result else {
                return Err(format!("replacement was not committed: {result:?}").into());
            };

            assert_eq!(
                read_impact(h, request).await?,
                fixtures["owner_unavailable"]
            );
            let mut next = request.clone();
            let node_bytes = *successor.fact().node_id().as_bytes();
            let node_id: String =
                sqlx::query_scalar("SELECT (encode($1::bytea,'hex')::uuid)::text")
                    .bind(node_bytes.as_slice())
                    .fetch_one(&h.pool)
                    .await?;
            next["node_id"] = json!(node_id);
            next["registration_revision"] =
                json!(successor.fact().registration_revision().to_string());
            next["scope_ownership_generation"] =
                json!(replacement.assignment.ownership_generation.to_string());
            let after = read_impact(h, &next).await?;
            assert_eq!(after["scope"], next);
            assert_eq!(after["runtime"]["ready"], false);
            assert_eq!(after["resident_sessions"], before["resident_sessions"]);
            Ok(())
        })
    })
}

async fn enable(h: &Harness) -> TestResult {
    sqlx::query("GRANT EXECUTE ON FUNCTION public.game_maintenance_channel_impact_v1(uuid,uuid,uuid,numeric,numeric) TO oteryn_game_runtime")
        .execute(&h.pool)
        .await?;
    Ok(())
}

const WINDOW: &str = "0d000000-0000-7000-8000-000000000001";
const WORLD: &str = "0d000000-0000-7000-8000-000000000002";
const OTHER_WORLD: &str = "0d000000-0000-7000-8000-000000000003";

#[test]
fn gpo_1_window_owner_requires_opt_in_and_preserves_the_original_scope_and_bounds() -> TestResult {
    run_case("gpo_1_window_owner", |h| {
        Box::pin(async move {
            for (role, function) in [
                (
                    "oteryn_game_control",
                    "game_register_maintenance_window_v1(uuid,uuid,timestamptz,timestamptz)",
                ),
                (
                    "oteryn_game_control",
                    "game_cancel_maintenance_window_v1(uuid,uuid)",
                ),
                (
                    "oteryn_game_runtime",
                    "game_read_maintenance_window_v1(uuid,uuid)",
                ),
                (
                    "oteryn_game_runtime",
                    "game_lock_maintenance_window_v1(uuid,uuid)",
                ),
            ] {
                let allowed: bool =
                    sqlx::query_scalar("SELECT has_function_privilege($1,$2,'EXECUTE')")
                        .bind(role)
                        .bind(function)
                        .fetch_one(&h.pool)
                        .await?;
                assert!(!allowed, "{role} {function}");
            }
            enable_windows(h).await?;

            let mut control = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_control")
                .execute(&mut *control)
                .await?;
            for (world, end, expected) in [
                (WORLD, "2099-01-02T00:00:00Z", "created"),
                (WORLD, "2099-01-02T00:00:00Z", "retained"),
                (OTHER_WORLD, "2099-01-02T00:00:00Z", "conflict"),
                (WORLD, "2099-01-03T00:00:00Z", "conflict"),
                (WORLD, "2099-01-01T00:00:00Z", "invalid"),
                (WORLD, "infinity", "invalid"),
            ] {
                let status: String = sqlx::query_scalar(
                    "SELECT public.game_register_maintenance_window_v1(
                         $1::text::uuid,$2::text::uuid,'2099-01-01T00:00:00Z',$3::text::timestamptz)",
                ).bind(WINDOW).bind(world).bind(end).fetch_one(&mut *control).await?;
                assert_eq!(status, expected);
            }
            control.commit().await?;

            let mut control = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_control")
                .execute(&mut *control)
                .await?;
            let cancel = "SELECT public.game_cancel_maintenance_window_v1($1::text::uuid,$2::text::uuid)::text";
            let wrong: Option<String> = sqlx::query_scalar(cancel)
                .bind(WINDOW)
                .bind(OTHER_WORLD)
                .fetch_one(&mut *control)
                .await?;
            assert_eq!(wrong, None);
            let cancelled: String = sqlx::query_scalar(cancel)
                .bind(WINDOW)
                .bind(WORLD)
                .fetch_one(&mut *control)
                .await?;
            let replay: String = sqlx::query_scalar(cancel)
                .bind(WINDOW)
                .bind(WORLD)
                .fetch_one(&mut *control)
                .await?;
            assert_eq!(replay, cancelled);
            let registered: String = sqlx::query_scalar(
                "SELECT public.game_register_maintenance_window_v1(
                    $1::text::uuid,$2::text::uuid,'2099-01-01T00:00:00Z','2099-01-02T00:00:00Z')",
            )
            .bind(WINDOW)
            .bind(WORLD)
            .fetch_one(&mut *control)
            .await?;
            assert_eq!(registered, "retained");
            control.commit().await?;

            let mut runtime = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *runtime)
                .await?;
            let visible: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM public.game_read_maintenance_window_v1($1::text::uuid,$2::text::uuid))",
            ).bind(WINDOW).bind(WORLD).fetch_one(&mut *runtime).await?;
            assert!(
                !visible,
                "exact registration replay must leave the cancellation in effect"
            );
            runtime.rollback().await?;
            Ok(())
        })
    })
}

#[test]
fn gpo_1_window_lock_requires_current_time_and_serializes_cancellation() -> TestResult {
    run_case("gpo_1_window_lock", |h| {
        Box::pin(async move {
            enable_windows(h).await?;
            let mut control = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_control")
                .execute(&mut *control)
                .await?;
            let windows = sqlx::query_scalar::<_, String>(
                "SELECT public.game_register_maintenance_window_v1(id,$1::text::uuid,
                            statement_timestamp() + starts, statement_timestamp() + ends)
                 FROM (VALUES
                     (uuidv7(),'-2 hours'::interval,'-1 hour'::interval),
                     ($2::text::uuid,'-1 hour'::interval,'1 hour'::interval),
                     (uuidv7(),'1 hour'::interval,'2 hours'::interval)
                 ) schedule(id,starts,ends)",
            )
            .bind(WORLD)
            .bind(WINDOW)
            .fetch_all(&mut *control)
            .await?;
            assert_eq!(windows, ["created"; 3]);
            control.commit().await?;

            let mut runtime = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *runtime)
                .await?;
            // Discover just the test windows as fixture setup. Runtime cannot see the table.
            let ids: Vec<String> = sqlx::query_scalar(
                "SELECT window_id::text FROM public.admin_maintenance_windows
                 WHERE world_id=$1::text::uuid ORDER BY starts_at",
            )
            .bind(WORLD)
            .fetch_all(&h.pool)
            .await?;
            let read = "SELECT EXISTS (SELECT FROM public.game_read_maintenance_window_v1($1::text::uuid,$2::text::uuid))";
            let lock = "SELECT EXISTS (SELECT FROM public.game_lock_maintenance_window_v1($1::text::uuid,$2::text::uuid))";
            assert_eq!(ids.len(), 3);
            for (id, expected_read, expected_lock) in [
                (&ids[0], false, false),
                (&ids[1], true, true),
                (&ids[2], true, false),
            ] {
                let visible: bool = sqlx::query_scalar(read)
                    .bind(id)
                    .bind(WORLD)
                    .fetch_one(&mut *runtime)
                    .await?;
                let locked: bool = sqlx::query_scalar(lock)
                    .bind(id)
                    .bind(WORLD)
                    .fetch_one(&mut *runtime)
                    .await?;
                assert_eq!(visible, expected_read);
                assert_eq!(locked, expected_lock);
            }

            let mut cancellation = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_control")
                .execute(&mut *cancellation)
                .await?;
            sqlx::query("SET LOCAL lock_timeout = '100ms'")
                .execute(&mut *cancellation)
                .await?;
            let cancel = "SELECT public.game_cancel_maintenance_window_v1($1::text::uuid,$2::text::uuid) IS NOT NULL";
            let result = sqlx::query_scalar::<_, bool>(cancel)
                .bind(WINDOW)
                .bind(WORLD)
                .fetch_one(&mut *cancellation)
                .await;
            assert!(
                matches!(&result, Err(error) if error.as_database_error().and_then(|db| db.code()).as_deref() == Some("55P03")),
                "{result:?}"
            );
            cancellation.rollback().await?;
            runtime.commit().await?;

            let mut control = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_control")
                .execute(&mut *control)
                .await?;
            let cancelled: bool = sqlx::query_scalar(cancel)
                .bind(WINDOW)
                .bind(WORLD)
                .fetch_one(&mut *control)
                .await?;
            assert!(cancelled);
            control.commit().await?;
            let mut runtime = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *runtime)
                .await?;
            let locked: bool = sqlx::query_scalar(lock)
                .bind(WINDOW)
                .bind(WORLD)
                .fetch_one(&mut *runtime)
                .await?;
            assert!(!locked);
            runtime.rollback().await?;
            Ok(())
        })
    })
}

#[test]
fn gpo_1_scope_impact_reads_the_exact_world_or_node_cohort_with_its_window() -> TestResult {
    run_case("gpo_1_scope_impact", |h| {
        Box::pin(async move {
            use crate::bestiary_postgres_harness::id;
            use crate::foundation::{ChannelId, RuntimeScopeRefV1};

            let scope_fixtures: Value = serde_json::from_str(include_str!(
                "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-1/maintenance-scope-impact.v1.json"
            ))?;
            let fixture: Value = serde_json::from_str(FIXTURES)?;
            let first = &fixture["request"];
            let world = first["world_id"].as_str().ok_or("missing fixture World")?;
            let initial_scope = scope()?;
            let second_id = ChannelId::decode(&id(44)).map_err(debug)?;
            sqlx::query(
                "INSERT INTO game_control_scope_grants (control_role,world_id,channel_id,operation)
                 VALUES (session_user,$1::text::uuid,encode($2,'hex')::uuid,1)",
            )
            .bind(world)
            .bind(second_id.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
            let node = register(&h.root, 2).await?;
            let assignment = h
                .writer
                .submit(&AssignmentRequest {
                    actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                    operation_key: OperationKey::from_bytes([9; 32]),
                    command: AssignmentCommand::Assign {
                        scope: RuntimeScopeRefV1::channel(initial_scope.world_id(), second_id),
                        target: node.fact(),
                    },
                })
                .await
                .map_err(debug)?;
            assert!(matches!(assignment, AssignmentOutcome::Committed(_)));

            enable_windows(h).await?;
            sqlx::query("GRANT EXECUTE ON FUNCTION public.game_maintenance_scope_impact_v1(uuid,uuid,uuid) TO oteryn_game_runtime")
                .execute(&h.pool).await?;
            let mut control = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_control")
                .execute(&mut *control)
                .await?;
            let created: String = sqlx::query_scalar(
                "SELECT public.game_register_maintenance_window_v1($1::text::uuid,$2::text::uuid,'2099-01-01T00:00:00Z','2099-01-02T00:00:00Z')",
            ).bind(WINDOW).bind(world).fetch_one(&mut *control).await?;
            assert_eq!(created, "created");
            control.commit().await?;

            let mut runtime = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *runtime)
                .await?;
            let impact = "SELECT public.game_maintenance_scope_impact_v1($1::text::uuid,$2::text::uuid,$3::text::uuid)";
            let world_snapshot: Value = sqlx::query_scalar(impact)
                .bind(WINDOW)
                .bind(world)
                .bind(Option::<&str>::None)
                .fetch_one(&mut *runtime)
                .await?;
            assert_eq!(world_snapshot, scope_fixtures["world_snapshot"]);

            let first_node = first["node_id"].as_str().ok_or("missing fixture node")?;
            let node_snapshot: Value = sqlx::query_scalar(impact)
                .bind(WINDOW)
                .bind(world)
                .bind(first_node)
                .fetch_one(&mut *runtime)
                .await?;
            assert_eq!(node_snapshot["node_id"], first_node);
            assert_eq!(node_snapshot["window"], world_snapshot["window"]);
            assert_eq!(node_snapshot["channels"], json!([fixture["snapshot"]]));
            let wrong_world: Value = sqlx::query_scalar(impact)
                .bind(WINDOW)
                .bind(OTHER_WORLD)
                .bind(first_node)
                .fetch_one(&mut *runtime)
                .await?;
            assert_eq!(
                wrong_world,
                json!({"outcome":"not_issued","code":"ADM_PRECONDITION_FAILED"})
            );
            runtime.rollback().await?;
            Ok(())
        })
    })
}

async fn enable_windows(h: &Harness) -> TestResult {
    sqlx::query(
        "GRANT EXECUTE ON FUNCTION
        public.game_register_maintenance_window_v1(uuid,uuid,timestamptz,timestamptz),
        public.game_cancel_maintenance_window_v1(uuid,uuid) TO oteryn_game_control",
    )
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "GRANT EXECUTE ON FUNCTION
        public.game_read_maintenance_window_v1(uuid,uuid),
        public.game_lock_maintenance_window_v1(uuid,uuid) TO oteryn_game_runtime",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

fn run_case(
    tag: &'static str,
    case: impl for<'a> FnOnce(&'a Harness) -> std::pin::Pin<Box<dyn Future<Output = TestResult> + 'a>>
    + Send
    + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            let result: TestResult = runtime().map_err(debug)?.block_on(async move {
                let h = Harness::create(admin, tag, false).await?;
                let result = case(&h).await;
                h.cleanup().await?;
                result?;
                eprintln!("GPO_1_MAINTENANCE_IMPACT_PG_EXECUTED case={tag}");
                Ok(())
            });
            result.map_err(debug)
        })?
        .join()
        .map_err(|_| "maintenance impact test thread failed")?
        .map_err(Into::into)
}

#[test]
fn gpo_1_job_admission_binds_the_approved_plan_and_commits_with_the_attempt_receipt() -> TestResult
{
    job_admission("gpo_1_job_admission", MaintenanceAction::EnterMaintenance)
}

/// RESTART drains under one grant and restarts under another. The command names the second.
#[test]
fn gpo_1_restart_admission_needs_both_stage_grants_of_both_actors() -> TestResult {
    job_admission("gpo_1_restart_admission", MaintenanceAction::Restart)
}

#[test]
fn gpo_1_stage_permissions_are_those_of_the_contract() -> TestResult {
    run_case("gpo_1_stage_permissions", |h| {
        Box::pin(async move {
            for action in [
                MaintenanceAction::EnterMaintenance,
                MaintenanceAction::ExitMaintenance,
                MaintenanceAction::Drain,
                MaintenanceAction::Restart,
            ] {
                let name = serde_json::to_value(action)?;
                let own: Option<String> =
                    sqlx::query_scalar("SELECT game_maintenance_stage_permission($1,NULL)")
                        .bind(name.as_str())
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(own.as_deref(), Some(action.permission()));
                for (stage, permission) in action.stages() {
                    // The grant a deferred stage is checked with, signed right and signed wrong.
                    let found: (Option<String>, Option<String>) = sqlx::query_as(
                        "SELECT game_admin_stage_permission(e,jsonb_build_object('operation', \
                           'world.maintenance.'||$2,'params',jsonb_build_object('permission',$3::text))), \
                         game_admin_stage_permission(e,jsonb_build_object('operation', \
                           'world.maintenance.'||$2,'params',jsonb_build_object('permission','game.ops.read'))) \
                         FROM jsonb_build_object('operation','world.maintenance.control', \
                           'params',jsonb_build_object('action',$1::text)) e",
                    )
                    .bind(name.as_str())
                    .bind(stage.name())
                    .bind(*permission)
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!(found, (Some((*permission).to_owned()), None));
                }
            }
            Ok(())
        })
    })
}

fn job_admission(name: &'static str, action: MaintenanceAction) -> TestResult {
    run_case(name, move |h| {
        Box::pin(async move {
            use oteryn_gameplay_durability::admin_effects::{
                Attempt, AttemptError, authorize_effect, lock_effect_attempt,
                record_effect_attempt, register_effect_attempt, store_effect_preview,
            };
            let impact: Value = serde_json::from_str(FIXTURES)?;
            let channel = &impact["snapshot"];
            let target = json!({"world_id": WORLD, "node_id": null, "character_id": null, "account_ref": null});
            let mut channel_target = target.clone();
            channel_target["node_id"] = channel["scope"]["node_id"].clone();
            channel_target["channel_id"] = channel["scope"]["channel_id"].clone();
            let targets = [target.clone(), channel_target];
            let permissions: std::collections::BTreeSet<_> = action
                .stages()
                .iter()
                .map(|(_, permission)| *permission)
                .collect();
            let mut grants = Vec::new();
            for admin_id in ["requester", "approver"] {
                for permission in &permissions {
                    for target in &targets {
                        grants.push(json!({
                            "admin_id":admin_id,"operation":"world.maintenance.control","version":1,
                            "permission":permission,"target":target
                        }));
                    }
                }
            }
            let active: bool =
                sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,$1)")
                    .bind(sqlx::types::Json(grants))
                    .fetch_one(&h.pool)
                    .await?;
            assert!(active);
            let owned: bool =
                sqlx::query_scalar("SELECT game_admin_set_effect_owner('world/'||$1,'agent',1)")
                    .bind(WORLD)
                    .fetch_one(&h.pool)
                    .await?;
            assert!(owned);
            let provisioned: String = sqlx::query_scalar(
                "SELECT game_register_maintenance_window_v1($1::text::uuid,$2::text::uuid,
                    statement_timestamp()-interval '1 hour',statement_timestamp()+interval '1 hour')",
            ).bind(WINDOW).bind(WORLD).fetch_one(&h.pool).await?;
            assert_eq!(provisioned, "created");

            let (issued, expires): (String, String) = sqlx::query_as(
                "SELECT clock_timestamp()::text,(clock_timestamp()+interval '5 minutes')::text",
            )
            .fetch_one(&h.pool)
            .await?;
            let (starts_at, ends_at): (String, String) = sqlx::query_as(
                "SELECT (extract(epoch FROM starts_at)*1000000)::numeric(30,0)::text,
                        (extract(epoch FROM ends_at)*1000000)::numeric(30,0)::text
                   FROM public.game_read_maintenance_window_v1($1::text::uuid,$2::text::uuid)",
            )
            .bind(WINDOW)
            .bind(WORLD)
            .fetch_one(&h.pool)
            .await?;
            let plan: oteryn_admin_contracts::MaintenancePlan = serde_json::from_value(json!({
                "action":action,"world_id":WORLD,"node_id":channel["scope"]["node_id"],
                "build_revision":oteryn_error_codes::build_id(env!("CARGO_PKG_VERSION")),
                "window":{"window_id":WINDOW,"starts_at_unix_us":starts_at,"ends_at_unix_us":ends_at},
                "channels":[{
                    "channel_id":channel["scope"]["channel_id"],"node_id":channel["scope"]["node_id"],
                    "registration_revision":channel["scope"]["registration_revision"],
                    "scope_ownership_generation":channel["scope"]["scope_ownership_generation"],
                    "admission_state":channel["game_admission"]["state"],
                    "admission_revision":channel["game_admission"]["revision"],
                    "runtime_revision":channel["runtime"]["publication_revision"],
                    "ready":channel["runtime"]["ready"],
                    "active_sessions":channel["resident_sessions"]["active"],
                    "reconnecting_sessions":channel["resident_sessions"]["reconnecting"]
                }],
                "stages":action.stages().iter().map(|(stage, permission)| json!({
                    "stage":stage,"permission":permission,"deadline_unix_us":ends_at
                })).collect::<Vec<_>>()
            }))?;
            let mut typed: oteryn_admin_contracts::Request = serde_json::from_value(json!({
                "contract":oteryn_admin_contracts::CONTRACT,
                "operation":"world.maintenance.control","kind":"command","operation_version":1,
                "request_id":"0197b300-8000-7000-8000-000000000051",
                "admin_operation_id":"0197b300-8000-7000-8000-000000000052",
                "risk_class":"R4","dry_run":true,"target":target,
                "actor":{"admin_id":"requester","permission":action.permission(),"step_up_at":issued,
                         "roles":["game_operator"],"mfa_at":issued,"ip_hash":"fixture-operator","session_ref":"fixture-session"},
                "reason":{"code":"TEST","text":"maintenance","ticket_ref":"case-1"},
                "approvals":[],"issued_at":issued,"expires_at":expires,
                "params":{"maintenance_window_id":WINDOW,"action":action,
                    "expected_runtime_revision":channel["runtime"]["publication_revision"],
                    "expected_owner_epoch":channel["scope"]["scope_ownership_generation"],
                    "expected_build_revision":plan.build_revision,"readiness_ref":null},
                "nonce":"KSkpKSkpKSkpKSkpKSkpKQ","signer_key_id":"fixture-key","signature":""
            }))?;
            typed.signature = oteryn_admin_contracts::sign(
                &typed,
                &ed25519_dalek::SigningKey::from_bytes(&[41; 32]),
            )
            .map_err(debug)?;
            let preview = oteryn_admin_contracts::EffectPreview::new(
                &typed,
                oteryn_admin_contracts::PreviewImpact::WorldMaintenance { plan: plan.clone() },
            )
            .map_err(debug)?;
            let preview_digest = preview.digest().map_err(debug)?;
            let intent = oteryn_admin_contracts::effect_command_digest(&typed).map_err(debug)?;
            let plan_digest = oteryn_admin_contracts::digest(&plan).map_err(debug)?;
            let mut request = serde_json::to_value(typed)?;
            let plan = serde_json::to_value(plan)?;
            let artifact = serde_json::to_value(preview)?;
            let mut preview = h.pool.begin().await?;
            register_effect_attempt(&mut preview, &request, &intent, "agent", 1)
                .await
                .map_err(debug)?;
            authorize_effect(&mut preview, &request, &targets)
                .await
                .map_err(debug)?;
            store_effect_preview(&mut preview, &request, &preview_digest, &artifact)
                .await
                .map_err(debug)?;
            record_effect_attempt(&mut preview,&request,"agent",&json!({
                "request_id":request["request_id"],"admin_operation_id":request["admin_operation_id"]
            })).await.map_err(debug)?;
            preview.commit().await?;

            let approved_at: String = sqlx::query_scalar("SELECT clock_timestamp()::text")
                .fetch_one(&h.pool)
                .await?;
            request["request_id"] = json!("0197b300-8000-7000-8000-000000000053");
            request["admin_operation_id"] = json!("0197b300-8000-7000-8000-000000000054");
            request["dry_run"] = json!(false);
            request["issued_at"] = json!(approved_at);
            request["params"]["preview_digest"] = json!(preview_digest);
            request["approvals"] = json!([{"admin_id":"approver","approval_id":"window-approval","approved_at":approved_at}]);
            let mut execution: oteryn_admin_contracts::Request = serde_json::from_value(request)?;
            execution.signature = oteryn_admin_contracts::sign(
                &execution,
                &ed25519_dalek::SigningKey::from_bytes(&[41; 32]),
            )
            .map_err(debug)?;
            let execution_intent =
                oteryn_admin_contracts::effect_command_digest(&execution).map_err(debug)?;
            let request = serde_json::to_value(execution)?;
            let saved: bool = sqlx::query_scalar("SELECT game_admin_record_effect_approval($1)")
                .bind(sqlx::types::Json(json!({
                    "contract":"oteryn.admin-effect-approval.v1",
                    "approval_id":"window-approval","operation_id":request["admin_operation_id"],
                    "requester":"requester","approver":"approver","approved_at":approved_at,
                    "approver_step_up_at":issued,"authority_revision":1,"approval_revision":1,
                    "preview_digest":preview_digest
                })))
                .fetch_one(&h.pool)
                .await?;
            assert!(saved);

            let admission =
                "SELECT status,job_id::text FROM public.game_admit_maintenance_job_v1($1,$2,$3,$4)";
            let mut missing_receipt = h.pool.begin().await?;
            register_effect_attempt(
                &mut missing_receipt,
                &request,
                &execution_intent,
                "agent",
                1,
            )
            .await
            .map_err(debug)?;
            let unsealed: String = sqlx::query_scalar(
                "SELECT status FROM public.game_admit_maintenance_job_v1($1,$2,$3,$4)",
            )
            .bind(sqlx::types::Json(&request))
            .bind(sqlx::types::Json(&targets))
            .bind(sqlx::types::Json(&plan))
            .bind(&plan_digest)
            .fetch_one(&mut *missing_receipt)
            .await?;
            assert_eq!(unsealed, "admitted");
            let rejected = missing_receipt
                .commit()
                .await
                .expect_err("job without its receipt must roll back");
            assert_eq!(
                rejected
                    .as_database_error()
                    .and_then(|error| error.code())
                    .as_deref(),
                Some("23514")
            );

            let mut tx = h.pool.begin().await?;
            register_effect_attempt(&mut tx, &request, &execution_intent, "agent", 1)
                .await
                .map_err(debug)?;
            assert_eq!(
                lock_effect_attempt(&mut tx, &request, "agent")
                    .await
                    .map_err(debug)?,
                Attempt::Registered
            );
            let mut altered_plan = plan.clone();
            altered_plan["node_id"] = json!(WORLD);
            let stale: (String, Option<String>) = sqlx::query_as(admission)
                .bind(sqlx::types::Json(&request))
                .bind(sqlx::types::Json(&targets))
                .bind(sqlx::types::Json(altered_plan))
                .bind(&plan_digest)
                .fetch_one(&mut *tx)
                .await?;
            assert_eq!(stale, ("ADM_PREVIEW_STALE".to_owned(), None));
            let narrowed: (String, Option<String>) = sqlx::query_as(admission)
                .bind(sqlx::types::Json(&request))
                .bind(sqlx::types::Json(&targets[..1]))
                .bind(sqlx::types::Json(&plan))
                .bind(&plan_digest)
                .fetch_one(&mut *tx)
                .await?;
            assert_eq!(narrowed, ("ADM_FORBIDDEN".to_owned(), None));
            // Without any one grant of either actor the job is refused; nothing else changes.
            for admin in ["requester", "approver"] {
                for permission in &permissions {
                    for target in &targets {
                        let mut revoked = tx.begin().await?;
                        let changed = sqlx::query(
                            "UPDATE admin_effect_authority SET grants=(SELECT jsonb_agg(g) \
                               FROM jsonb_array_elements(grants) g WHERE NOT g @> $1) WHERE singleton",
                        )
                        .bind(sqlx::types::Json(json!({
                            "admin_id":admin,"permission":permission,"target":target
                        })))
                        .execute(&mut *revoked)
                        .await?;
                        assert_eq!(changed.rows_affected(), 1);
                        let refused: (String, Option<String>) = sqlx::query_as(admission)
                            .bind(sqlx::types::Json(&request))
                            .bind(sqlx::types::Json(&targets))
                            .bind(sqlx::types::Json(&plan))
                            .bind(&plan_digest)
                            .fetch_one(&mut *revoked)
                            .await?;
                        assert_eq!(
                            refused,
                            ("ADM_FORBIDDEN".to_owned(), None),
                            "{admin} {permission}"
                        );
                        revoked.rollback().await?;
                    }
                }
            }
            let (status, job): (String, Option<String>) = sqlx::query_as(admission)
                .bind(sqlx::types::Json(&request))
                .bind(sqlx::types::Json(&targets))
                .bind(sqlx::types::Json(&plan))
                .bind(&plan_digest)
                .fetch_one(&mut *tx)
                .await?;
            assert_eq!(status, "admitted");
            let job = job.ok_or("admission receipt needs a Job ID")?;
            let receipt = json!({
                "request_id":request["request_id"],"operation_id":request["admin_operation_id"],
                "result":{"operation":"world.maintenance.control","result":{
                    "kind":"admitted","maintenance_job_id":job,"plan_digest":plan_digest,
                    "world_id":WORLD,"node_id":plan["node_id"],"window":plan["window"]
                }}
            });
            sqlx::query("INSERT INTO public.admin_node_receipts VALUES ($1::text::uuid,$2::text::uuid,$3,$4)")
                .bind(request["admin_operation_id"].as_str())
                .bind(request["request_id"].as_str())
                .bind(&execution_intent)
                .bind(sqlx::types::Json(&receipt))
                .execute(&mut *tx)
                .await?;
            record_effect_attempt(&mut tx, &request, "agent", &receipt)
                .await
                .map_err(debug)?;
            tx.commit().await?;

            let mut replay = h.pool.begin().await?;
            assert_eq!(
                lock_effect_attempt(&mut replay, &request, "agent")
                    .await
                    .map_err(debug)?,
                Attempt::Recorded
            );
            let stored: Value = sqlx::query_scalar(
                "SELECT receipt FROM public.admin_node_receipts WHERE operation_id=$1::text::uuid",
            )
            .bind(request["admin_operation_id"].as_str())
            .fetch_one(&mut *replay)
            .await?;
            assert_eq!(stored, receipt);
            let mut conflict = request.clone();
            conflict["params"]["expected_build_revision"] = json!("different-build");
            let mut conflict: oteryn_admin_contracts::Request = serde_json::from_value(conflict)?;
            conflict.signature = oteryn_admin_contracts::sign(
                &conflict,
                &ed25519_dalek::SigningKey::from_bytes(&[41; 32]),
            )
            .map_err(debug)?;
            let conflicting_intent =
                oteryn_admin_contracts::effect_command_digest(&conflict).map_err(debug)?;
            assert!(matches!(
                register_effect_attempt(
                    &mut replay,
                    &serde_json::to_value(conflict)?,
                    &conflicting_intent,
                    "agent",
                    1
                )
                .await,
                Err(AttemptError::Conflict)
            ));
            replay.rollback().await?;
            let (count, durable_id): (i64, String) = sqlx::query_as(
                "SELECT count(*),min(job_id::text) FROM public.admin_maintenance_jobs",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!((count, durable_id.as_str()), (1, job.as_str()));
            sqlx::query("GRANT EXECUTE ON FUNCTION public.game_read_maintenance_job_v1(uuid,uuid) TO oteryn_game_runtime")
                .execute(&h.pool)
                .await?;
            let mut read_tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *read_tx)
                .await?;
            let read = "SELECT plan_digest,plan,stage_receipts
                          FROM public.game_read_maintenance_job_v1($1::text::uuid,$2::text::uuid)";
            let admitted: (String, Value, Value) = sqlx::query_as(read)
                .bind(WORLD)
                .bind(&job)
                .fetch_one(&mut *read_tx)
                .await?;
            assert_eq!(admitted, (plan_digest, plan, json!([])));
            let out_of_scope: Option<(String, Value, Value)> = sqlx::query_as(read)
                .bind(WINDOW)
                .bind(&job)
                .fetch_optional(&mut *read_tx)
                .await?;
            assert!(out_of_scope.is_none());
            read_tx.rollback().await?;
            Ok(())
        })
    })
}

#[test]
fn gpo_1_drain_population_requires_a_current_closed_revision_and_excludes_only_terminal_sessions()
-> TestResult {
    run_case("gpo_1_drain_population", |h| {
        Box::pin(async move {
            use crate::bestiary_postgres_harness::{SESSION, id};

            let functions = [
                "public.game_lock_world_drain_population_v1(uuid,uuid)",
                "public.game_read_maintenance_job_v1(uuid,uuid)",
            ];
            for function in functions {
                let enabled: bool = sqlx::query_scalar(
                    "SELECT has_function_privilege('oteryn_game_runtime',$1,'EXECUTE')",
                )
                .bind(function)
                .fetch_one(&h.pool)
                .await?;
                assert!(!enabled, "{function}");
            }
            sqlx::query("GRANT EXECUTE ON FUNCTION public.game_lock_world_drain_population_v1(uuid,uuid) TO oteryn_game_runtime")
                .execute(&h.pool)
                .await?;
            let fixtures: Value = serde_json::from_str(FIXTURES)?;
            let world = fixtures["request"]["world_id"]
                .as_str()
                .ok_or("fixture needs its harness World ID")?;
            let evidence = "SELECT public.game_lock_world_drain_population_v1(
                $1::text::uuid,$2::text::uuid)";
            let missing: String = sqlx::query_scalar(evidence)
                .bind(world)
                .bind(WINDOW)
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(missing, "admission_changed");

            let revision: String = sqlx::query_scalar(
                "INSERT INTO public.admin_world_admission VALUES
                    ($1::text::uuid,'maintenance',uuidv7()) RETURNING revision::text",
            )
            .bind(world)
            .fetch_one(&h.pool)
            .await?;
            let session = id(SESSION);
            let revoked = sqlx::query(
                "UPDATE public.game_durability_reconnect_sessions SET security_revoked=true
                 WHERE game_session_id=encode($1,'hex')::uuid AND world_id=$2::text::uuid
                   AND current_generation=1",
            )
            .bind(session.as_slice())
            .bind(world)
            .execute(&h.pool)
            .await?;
            assert_eq!(revoked.rows_affected(), 1);
            let pending: String = sqlx::query_scalar(evidence)
                .bind(world)
                .bind(&revision)
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(pending, "sessions_pending");

            let retired = sqlx::query(
                "UPDATE public.game_durability_reconnect_sessions SET session_state=3
                 WHERE game_session_id=encode($1,'hex')::uuid AND world_id=$2::text::uuid
                   AND current_generation=1",
            )
            .bind(session.as_slice())
            .bind(world)
            .execute(&h.pool)
            .await?;
            assert_eq!(retired.rows_affected(), 1);
            let mut commit_fence = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *commit_fence)
                .await?;
            let empty: String = sqlx::query_scalar(evidence)
                .bind(world)
                .bind(&revision)
                .fetch_one(&mut *commit_fence)
                .await?;
            assert_eq!(empty, "empty");

            let reopen = "UPDATE public.admin_world_admission SET state='open', revision=uuidv7()
                          WHERE world_id=$1::text::uuid";
            let mut competing = h.pool.begin().await?;
            sqlx::query("SET LOCAL lock_timeout='100ms'")
                .execute(&mut *competing)
                .await?;
            let blocked = sqlx::query(reopen)
                .bind(world)
                .execute(&mut *competing)
                .await
                .expect_err("reopening cannot replace the checked revision before commit");
            assert_eq!(
                blocked
                    .as_database_error()
                    .and_then(|error| error.code())
                    .as_deref(),
                Some("55P03")
            );
            competing.rollback().await?;
            commit_fence.commit().await?;
            sqlx::query(reopen).bind(world).execute(&h.pool).await?;
            let superseded: String = sqlx::query_scalar(evidence)
                .bind(world)
                .bind(&revision)
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(superseded, "admission_changed");
            Ok(())
        })
    })
}
