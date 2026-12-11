//! Stall one staged item move before the writer can commit it.
use super::TestResult;

pub(super) async fn while_receipt_staged<T: std::fmt::Debug>(
    pool: &sqlx::PgPool,
    operation: impl Future<Output = T>,
    change: impl Future<Output = TestResult>,
) -> TestResult<T> {
    sqlx::raw_sql(
        "CREATE FUNCTION hold_drop_receipt() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN PERFORM pg_advisory_xact_lock(8042); RETURN NEW; END $$;
         CREATE TRIGGER hold_drop_receipt BEFORE INSERT ON game_item_loop_move_receipts
         FOR EACH ROW EXECUTE FUNCTION hold_drop_receipt()",
    )
    .execute(pool)
    .await?;
    let mut gate = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(8042)")
        .execute(&mut *gate)
        .await?;
    tokio::pin!(operation);
    tokio::select! {
        result = &mut operation => return Err(format!("move finished before staging its receipt: {result:?}").into()),
        waiting = wait_for_drop_gate(pool, 8042) => waiting?,
    }
    change.await?;
    gate.commit().await?;
    Ok(operation.await)
}

pub(super) async fn wait_for_drop_gate(pool: &sqlx::PgPool, key: i64) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_locks
                 WHERE locktype = 'advisory' AND objid = $1::bigint AND NOT granted
                   AND database = (SELECT oid FROM pg_database WHERE datname = current_database()))",
            )
            .bind(key)
            .fetch_one(pool)
            .await?;
            if waiting {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    Ok(())
}
