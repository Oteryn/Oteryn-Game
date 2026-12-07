use crate::bestiary_postgres_harness::{
    Harness, TestResult, configured_admin, debug, register, runtime, scope,
};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentPredecessor, AssignmentRequest, ControlActor,
    OperationKey,
};
use serde_json::{Value, json};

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
