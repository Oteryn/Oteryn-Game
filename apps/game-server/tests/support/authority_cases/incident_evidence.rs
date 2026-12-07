//! Qualification of the Game ledger-to-evidence transaction boundary.
use crate::bestiary_postgres_harness as fixture;
use sqlx::{PgConnection, postgres::PgQueryResult, types::Uuid};
use std::time::Duration;

#[test]
fn gpo10_postgres_projects_only_committed_case_linked_game_receipts() -> fixture::TestResult {
    run_projection_case("incident_evidence", false)
}

#[test]
fn gpo10_postgres_serializes_receipts_with_scope_activation() -> fixture::TestResult {
    run_projection_case("incident_evidence_activation", true)
}

fn run_projection_case(tag: &'static str, activation: bool) -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(check(admin, tag, activation))
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "incident evidence thread failed")??;
    Ok(())
}

async fn check(admin: String, tag: &str, activation: bool) -> fixture::TestResult {
    let h = fixture::Harness::create(admin, tag, false).await?;
    let result = if activation {
        async {
            assert_activation_serializes(&h.pool, false).await?;
            assert_activation_serializes(&h.pool, true).await
        }
        .await
    } else {
        assert_projection(&h.pool).await
    };
    h.cleanup().await?;
    result
}

async fn assert_projection(pool: &sqlx::PgPool) -> fixture::TestResult {
    let (case, world, other_world, character): (Uuid, Uuid, Uuid, Uuid) = sqlx::query_as(
        "SELECT gen_random_uuid(),gen_random_uuid(),gen_random_uuid(),gen_random_uuid()",
    )
    .fetch_one(pool)
    .await?;
    let scope: Uuid = sqlx::query_scalar(
        "INSERT INTO incident_evidence_scopes(case_id,world_id,character_id)
         VALUES($1,$2,$3) RETURNING scope_ref",
    )
    .bind(case)
    .bind(world)
    .bind(character)
    .fetch_one(pool)
    .await?;

    let mut tx = pool.begin().await?;
    append_native_receipt(&mut tx, case, world, character, "succeeded").await?;
    tx.commit().await?;
    let enabled: bool = sqlx::query_scalar(
        "UPDATE incident_evidence_scopes SET enabled=true WHERE scope_ref=$1
         RETURNING source_revision=0",
    )
    .bind(scope)
    .fetch_one(pool)
    .await?;
    assert!(enabled, "disabled scope captured a receipt");

    let mut tx = pool.begin().await?;
    append_native_receipt(&mut tx, case, world, character, "succeeded").await?;
    tx.rollback().await?;

    let mut tx = pool.begin().await?;
    append_native_receipt(&mut tx, case, world, character, "rejected").await?;
    append_native_receipt(&mut tx, case, other_world, character, "succeeded").await?;
    append_native_receipt(&mut tx, case, world, character, "succeeded").await?;
    append_native_receipt(&mut tx, case, world, character, "succeeded").await?;
    tx.commit().await?;

    let revisions: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT source_revision,source_digest = sha256(canonical_request)
         FROM incident_evidence_events
         JOIN admin_command_ledger ON ledger_id = source_ledger_id
         WHERE scope_ref=$1 ORDER BY source_revision",
    )
    .bind(scope)
    .fetch_all(pool)
    .await?;
    assert_eq!(revisions, [(1, true), (2, true)]);
    Ok(())
}

async fn assert_activation_serializes(pool: &sqlx::PgPool, insert: bool) -> fixture::TestResult {
    let (case, world, character, scope): (Uuid, Uuid, Uuid, Uuid) = sqlx::query_as(
        "SELECT gen_random_uuid(),gen_random_uuid(),gen_random_uuid(),gen_random_uuid()",
    )
    .fetch_one(pool)
    .await?;
    let mut enabling = pool.begin().await?;
    let enabling_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *enabling)
        .await?;
    let create =
        "INSERT INTO incident_evidence_scopes(scope_ref,case_id,world_id,character_id,enabled)
                  VALUES($1,$2,$3,$4,$5)";
    let statement = sqlx::query(create)
        .bind(scope)
        .bind(case)
        .bind(world)
        .bind(character)
        .bind(insert);
    if insert {
        statement.execute(&mut *enabling).await?;
    } else {
        statement.execute(pool).await?;
        sqlx::query("UPDATE incident_evidence_scopes SET enabled=true WHERE scope_ref=$1")
            .bind(scope)
            .execute(&mut *enabling)
            .await?;
    }
    let covered_from: i64 = sqlx::query_scalar(
        "SELECT ceil(extract(epoch FROM covered_from))::bigint
         FROM incident_evidence_scopes WHERE scope_ref=$1",
    )
    .bind(scope)
    .fetch_one(&mut *enabling)
    .await?;
    let mut writer = pool.begin().await?;
    let writer_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *writer)
        .await?;
    {
        let append = append_native_receipt(&mut writer, case, world, character, "succeeded");
        tokio::pin!(append);
        let observe_blocked = async {
            loop {
                let ready: bool = sqlx::query_scalar(
                "SELECT $1 = ANY(pg_blocking_pids($2)) AND clock_timestamp() >= to_timestamp($3::bigint)",
            )
            .bind(enabling_pid)
            .bind(writer_pid)
            .bind(covered_from)
            .fetch_one(pool)
            .await?;
                if ready {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            early = &mut append => {
                early?;
                return Err("receipt skipped the scope activation lock".into());
            }
            blocked = tokio::time::timeout(Duration::from_secs(5), observe_blocked) => blocked??,
        }
        enabling.commit().await?;
        tokio::time::timeout(Duration::from_secs(5), append).await??;
    }
    writer.commit().await?;
    let captured: (i64, bool) = sqlx::query_as(
        "SELECT source_revision, occurred_at >= to_timestamp($2::bigint)
         FROM incident_evidence_events WHERE scope_ref=$1",
    )
    .bind(scope)
    .bind(covered_from)
    .fetch_one(pool)
    .await?;
    assert_eq!(captured, (1, true));
    Ok(())
}

async fn append_native_receipt(
    tx: &mut PgConnection,
    case: Uuid,
    world: Uuid,
    character: Uuid,
    status: &str,
) -> Result<PgQueryResult, sqlx::Error> {
    let target =
        serde_json::json!({"world_id":world.to_string(),"character_id":character.to_string()});
    let request = serde_json::json!({"target":target,"reason":{"ticket_ref":case.to_string()}});
    sqlx::query(
        "INSERT INTO admin_command_ledger(ledger_id,request_id,admin_operation_id,operation,
             operation_version,params_digest,canonical_request,signer_key_id,admin_id,risk_class,
             target,status,effects,started_at,finished_at,agent_id)
         SELECT gen_random_uuid(),op,op,'sanction.notation.add',1,
                encode(sha256($1),'hex'),$1,'test-signer','test-actor','R2',
                $2,$3,'[]',clock_timestamp(),clock_timestamp(),'test-agent'
         FROM (SELECT gen_random_uuid() AS op) AS ids",
    )
    .bind(request.to_string().into_bytes())
    .bind(target)
    .bind(status)
    .execute(tx)
    .await
}
