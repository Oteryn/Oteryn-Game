use super::{Database, TestResult, id};
use oteryn_gameplay_durability::{
    GAME_MIGRATOR,
    adm_g18_migrations::{
        MigrationBatch, MigrationBatchError, pending_migrations, preview_maintenance_window,
    },
};
use sqlx::PgPool;
use std::time::Duration;
use tokio::time::Instant;

#[test]
fn adm_g18_pinned_migration_ddl_and_receipt_commit_or_rollback_together() -> TestResult {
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
    let mut migrations = GAME_MIGRATOR.iter().rev();
    let last = migrations.next().ok_or("missing final migration")?;
    let second = migrations
        .next()
        .ok_or("missing second-to-last migration")?;
    let prior = migrations.next().ok_or("missing migration predecessor")?;
    let database = Database::create_at(admin, "adm_g18_migrations", Some(prior.version)).await?;
    let result = exercise(&database.url, prior.version, second.version, last.version).await;
    let cleanup = database.cleanup().await;
    result?;
    cleanup
}

async fn exercise(url: &str, prior: i64, second: i64, last: i64) -> TestResult {
    let pool = PgPool::connect(url).await?;
    sqlx::query("CREATE TABLE migration_test_receipts (plan_end bigint PRIMARY KEY)")
        .execute(&pool)
        .await?;
    let initial = pending_migrations(&pool, deadline()).await?;
    assert_eq!(initial.applied_head(), Some(prior));
    assert_eq!(
        initial
            .pending()
            .iter()
            .map(|entry| entry.version())
            .collect::<Vec<_>>(),
        [second, last]
    );

    let mut drift = pool.begin().await?;
    sqlx::query("UPDATE _sqlx_migrations SET checksum = decode('00','hex') WHERE version = $1")
        .bind(prior)
        .execute(&mut *drift)
        .await?;
    let checksum = GAME_MIGRATOR
        .iter()
        .find(|m| m.version == prior)
        .ok_or("missing checksum")?;
    drift.commit().await?;
    assert!(matches!(
        pending_migrations(&pool, deadline()).await,
        Err(MigrationBatchError::LedgerMismatch)
    ));
    sqlx::query("UPDATE _sqlx_migrations SET checksum = $1 WHERE version = $2")
        .bind::<&[u8]>(checksum.checksum.as_ref())
        .bind(prior)
        .execute(&pool)
        .await?;

    GAME_MIGRATOR.run_to(second, &pool).await?;
    let batch = MigrationBatch::begin(&pool, deadline()).await?;
    assert!(matches!(
        batch.stage(&initial).await,
        Err(MigrationBatchError::StalePlan)
    ));
    let plan = pending_migrations(&pool, deadline()).await?;
    assert_eq!(plan.applied_head(), Some(second));

    let batch = MigrationBatch::begin(&pool, deadline()).await?;
    assert!(matches!(
        MigrationBatch::begin(&pool, deadline()).await,
        Err(MigrationBatchError::Busy)
    ));
    let mut transaction = batch.stage(&plan).await?;
    sqlx::query("INSERT INTO migration_test_receipts VALUES ($1)")
        .bind(last)
        .execute(&mut *transaction)
        .await?;
    transaction.rollback().await?;
    assert_eq!(pending_migrations(&pool, deadline()).await?, plan);
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM migration_test_receipts")
        .fetch_one(&pool)
        .await?;
    assert_eq!(receipts, 0);

    let batch = MigrationBatch::begin(&pool, deadline()).await?;
    let mut transaction = batch.stage(&plan).await?;
    sqlx::query("INSERT INTO migration_test_receipts VALUES ($1)")
        .bind(last)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    let committed = pending_migrations(&pool, deadline()).await?;
    assert!(committed.pending().is_empty());
    assert_eq!(committed.applied_head(), Some(last));
    let receipt: i64 = sqlx::query_scalar("SELECT plan_end FROM migration_test_receipts")
        .fetch_one(&pool)
        .await?;
    assert_eq!(receipt, last);
    check_maintenance_window(&pool).await?;
    pool.close().await;
    Ok(())
}

async fn check_maintenance_window(pool: &PgPool) -> TestResult {
    assert!(matches!(
        preview_maintenance_window(pool, "game-test", "apply-test", deadline()).await,
        Err(MigrationBatchError::NotInMaintenance)
    ));
    sqlx::query(
        "INSERT INTO admin_g18_maintenance_windows
         VALUES ('apply-test', 'game-test', clock_timestamp() - interval '1 minute',
                 clock_timestamp() + interval '5 minutes')",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO admin_world_admission VALUES
         (encode($1, 'hex')::uuid, 'maintenance', encode($2, 'hex')::uuid)",
    )
    .bind(id(5).as_slice())
    .bind(id(6).as_slice())
    .execute(pool)
    .await?;
    let approved = preview_maintenance_window(pool, "game-test", "apply-test", deadline()).await?;
    assert_eq!(approved.worlds().len(), 1);
    for state in ["open", "closed"] {
        sqlx::query(
            "INSERT INTO admin_world_admission VALUES
             (encode($1, 'hex')::uuid, $2, encode($1, 'hex')::uuid)
             ON CONFLICT (world_id) DO UPDATE SET state=EXCLUDED.state",
        )
        .bind(id(9).as_slice())
        .bind(state)
        .execute(pool)
        .await?;
        assert!(matches!(
            preview_maintenance_window(pool, "game-test", "apply-test", deadline()).await,
            Err(MigrationBatchError::NotInMaintenance)
        ));
    }
    sqlx::query("DELETE FROM admin_world_admission WHERE world_id=encode($1, 'hex')::uuid")
        .bind(id(9).as_slice())
        .execute(pool)
        .await?;
    let plan = pending_migrations(pool, deadline()).await?;
    let operation_id = id(7);
    let mut batch = MigrationBatch::begin(pool, deadline()).await?;
    batch.lock_maintenance(&approved, &operation_id, approved.closes_at()).await?;
    let staged = batch.stage(&plan).await?;
    staged.commit().await?;
    let receipt_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM admin_g18_migration_window_receipts WHERE operation_id=encode($1, 'hex')::uuid)",
    )
    .bind(operation_id.as_slice())
    .fetch_one(pool).await?;
    assert!(receipt_exists);

    sqlx::query("UPDATE admin_g18_maintenance_windows SET closes_at=clock_timestamp() WHERE window_id='apply-test'")
        .execute(pool).await?;
    assert!(matches!(
        preview_maintenance_window(pool, "game-test", "apply-test", deadline()).await,
        Err(MigrationBatchError::Expired)
    ));
    let mut transaction = pool.begin().await?;
    sqlx::query(
        "INSERT INTO admin_g18_migration_window_receipts VALUES
         (encode($1, 'hex')::uuid, 'apply-test', clock_timestamp() - interval '1 second')",
    )
    .bind(id(8).as_slice())
    .execute(&mut *transaction)
    .await?;
    let error = transaction
        .commit()
        .await
        .expect_err("expired window must abort commit");
    assert_eq!(
        error
            .as_database_error()
            .and_then(|error| error.code())
            .as_deref(),
        Some("AD001")
    );
    Ok(())
}
