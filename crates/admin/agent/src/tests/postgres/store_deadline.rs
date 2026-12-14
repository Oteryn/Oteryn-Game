use super::*;
use std::time::Duration;

#[test]
fn postgres_blocked_result_retention_expires_before_commit() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(blocked_retention)
}

async fn blocked_retention(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    let mut blocker = pool.begin().await?;
    blocker
        .execute("LOCK TABLE admin_idempotency IN ACCESS EXCLUSIVE MODE")
        .await?;
    drop(pool.acquire().await?);
    let r = request()?;
    let digest = digest(&r.params)?;
    let value = response(&r);
    let mut store = PostgresStore { pool: pool.clone() };
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        store.finish(
            &r,
            &digest,
            &value,
            NOW,
            tokio::time::Instant::now() + Duration::from_millis(100),
        ),
    )
    .await?;
    assert_eq!(
        result.err(),
        Some(FinishError::NotIssued(ErrorCode::AdmExpired))
    );
    blocker.rollback().await?;
    assert!(
        store
            .lookup(&r.admin_operation_id)
            .await
            .map_err(code)?
            .is_none()
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_command_ledger WHERE admin_operation_id=$1::uuid",
    )
    .bind(&r.admin_operation_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(count, 0);
    Ok(())
}
