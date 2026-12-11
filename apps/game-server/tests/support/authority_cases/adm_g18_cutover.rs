use super::{Database, TestResult, id};
use oteryn_gameplay_durability::{
    GAME_MIGRATOR,
    adm_g18_cutover::{
        CUTOVER_RECEIPT_SCHEMA, CutoverBinding, CutoverError, CutoverInventory, StagedCutover,
        lookup_cutover, preview_cutover, stage_cutover,
    },
};
use oteryn_gameplay_native_admission_source::restore_notice::{RestoreNotice, encode};
use sqlx::{AssertSqlSafe, PgPool};
use std::time::Duration;
use tokio::time::Instant;

#[test]
fn adm_g18_database_cutover_and_receipt_commit_or_rollback_together() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let result = (|| -> TestResult {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(run(admin))
            })();
            let _ = send.send(result.map_err(|error| error.to_string()));
        })?;
    receive.recv_timeout(Duration::from_secs(120))??;
    Ok(())
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

async fn run(admin: String) -> TestResult {
    let migration = GAME_MIGRATOR
        .iter()
        .next()
        .ok_or("missing first migration")?
        .version;
    let control = Database::create_at(admin.clone(), "adm_g18_control", Some(migration)).await?;
    let pool = PgPool::connect(&control.url).await?;
    let result = compare_cutover(&admin, &pool).await;
    pool.close().await;
    let cleanup = control.cleanup().await;
    result?;
    cleanup
}

async fn compare_cutover(admin: &str, pool: &PgPool) -> TestResult {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let active = format!("adm_g18_live_{suffix}");
    let candidate = format!("adm_g18_stage_{suffix}");
    let retired = format!("adm_g18_retired_{suffix}");
    let inventory = CutoverInventory::new(active.clone(), candidate.clone(), retired.clone())?;

    let result = async {
        for name in [&active, &candidate] {
            sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
                .execute(pool)
                .await?;
        }
        exercise(pool, &inventory, &active, &candidate, &retired).await
    }
    .await;

    let admin_pool = PgPool::connect(admin).await?;
    for name in [&active, &candidate, &retired] {
        sqlx::query(AssertSqlSafe(format!(
            "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
        )))
        .execute(&admin_pool)
        .await?;
    }
    admin_pool.close().await;
    result
}

async fn exercise(
    pool: &PgPool,
    inventory: &CutoverInventory,
    active: &str,
    candidate: &str,
    retired: &str,
) -> TestResult {
    assert!(matches!(
        preview_cutover(pool, inventory, deadline()).await,
        Err(CutoverError::RequiresQuarantine)
    ));
    for name in [active, candidate] {
        sqlx::query(AssertSqlSafe(format!(
            "ALTER DATABASE {name} ALLOW_CONNECTIONS false"
        )))
        .execute(pool)
        .await?;
    }
    sqlx::raw_sql(CUTOVER_RECEIPT_SCHEMA).execute(pool).await?;
    let approved = preview_cutover(pool, inventory, deadline()).await?;
    let operation_id = id(1);
    let intent_digest = [2; 32];
    let notice = RestoreNotice {
        source_authority: "game-eu1".into(),
        restore_event_id: id(3),
        restored_generation: 1,
        new_recovery_generation: 2,
        restore_point: 1_790_000_000,
        backup_label: "eu1-daily".into(),
    };
    let binding = CutoverBinding::new(operation_id, intent_digest, &notice)?;
    let StagedCutover::Prepared {
        transaction,
        receipt,
    } = stage_cutover(pool, &approved, &binding, deadline()).await?
    else {
        return Err("fresh cutover did not stage".into());
    };
    assert!(matches!(
        stage_cutover(pool, &approved, &binding, deadline()).await,
        Err(CutoverError::Busy)
    ));
    assert!(
        lookup_cutover(pool, &operation_id, &intent_digest, deadline())
            .await?
            .is_none()
    );
    transaction.rollback().await?;
    assert_eq!(
        preview_cutover(pool, inventory, deadline()).await?,
        approved
    );
    assert!(
        lookup_cutover(pool, &operation_id, &intent_digest, deadline())
            .await?
            .is_none()
    );

    let StagedCutover::Prepared {
        transaction,
        receipt: retry_receipt,
    } = stage_cutover(pool, &approved, &binding, deadline()).await?
    else {
        return Err("rolled-back cutover did not stage again".into());
    };
    assert_eq!(receipt, retry_receipt);
    transaction.commit().await?;
    let retained_notice: String = sqlx::query_scalar(
        "SELECT restore_notice FROM public.adm_game_cutover_receipts
         WHERE operation_id = encode($1, 'hex')::uuid",
    )
    .bind(operation_id.as_slice())
    .fetch_one(pool)
    .await?;
    assert_eq!(
        retained_notice,
        encode(&notice).map_err(|error| format!("{error:?}"))?
    );
    for (name, expected_oid) in [
        (active, approved.candidate_oid()),
        (retired, approved.active_oid()),
    ] {
        let row: (i64, bool) = sqlx::query_as(
            "SELECT oid::bigint, datallowconn FROM pg_catalog.pg_database WHERE datname = $1",
        )
        .bind(name)
        .fetch_one(pool)
        .await?;
        assert_eq!(row, (expected_oid, false));
    }
    assert_eq!(
        lookup_cutover(pool, &operation_id, &intent_digest, deadline())
            .await?
            .as_ref(),
        Some(&receipt)
    );
    match stage_cutover(pool, &approved, &binding, deadline()).await? {
        StagedCutover::Recorded(replay) => assert_eq!(replay, receipt),
        StagedCutover::Prepared { .. } => return Err("committed cutover was staged twice".into()),
    }
    let conflict = CutoverBinding::new(operation_id, [5; 32], &notice)?;
    assert!(matches!(
        stage_cutover(pool, &approved, &conflict, deadline()).await,
        Err(CutoverError::IdempotencyConflict)
    ));
    let altered_notice = RestoreNotice {
        restore_point: notice.restore_point + 1,
        ..notice
    };
    let conflict = CutoverBinding::new(operation_id, intent_digest, &altered_notice)?;
    assert!(matches!(
        stage_cutover(pool, &approved, &conflict, deadline()).await,
        Err(CutoverError::IdempotencyConflict)
    ));
    Ok(())
}
