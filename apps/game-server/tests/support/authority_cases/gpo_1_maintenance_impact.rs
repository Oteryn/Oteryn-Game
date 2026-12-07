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
