//! Qualification of the Game ledger-to-evidence transaction boundary.
use crate::bestiary_postgres_harness as fixture;
use sqlx::{PgConnection, postgres::PgQueryResult, types::Uuid};

#[test]
fn gpo10_postgres_projects_only_committed_case_linked_game_receipts() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(check(admin))
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "incident evidence thread failed")??;
    Ok(())
}

async fn check(admin: String) -> fixture::TestResult {
    let h = fixture::Harness::create(admin, "incident_evidence", false).await?;
    let result = assert_projection(&h.pool).await;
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
