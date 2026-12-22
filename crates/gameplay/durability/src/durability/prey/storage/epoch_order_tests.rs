//! The newest reset epoch is the largest number, also when the count of digits changes.
use super::{Type2Transaction, reset_epoch};
use crate::bestiary_postgres_harness::{
    Database, TestResult, WORLD, configured_admin, debug, id, runtime,
};

#[test]
fn prey_reads_the_numerically_newest_reset_epoch_postgres() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime()
                .and_then(|rt| rt.block_on(exercise(admin)))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "reset epoch PostgreSQL thread")??;
    Ok(())
}

async fn exercise(admin: String) -> TestResult {
    let database = Database::create(admin, "prey_epoch", &crate::GAME_MIGRATOR).await?;
    let result = newest_epochs(&database.url).await;
    database.cleanup().await?;
    result
}

async fn newest_epochs(url: &str) -> TestResult {
    let pool = sqlx::PgPool::connect(url).await?;
    for epoch in 9..=11_i64 {
        sqlx::query(
            "INSERT INTO game_world_reset_history(world_id,reset_epoch,reset_day,reset_at_unix_ms,committed_at_unix_ms) \
             SELECT encode($1,'hex')::uuid,$2,game_server_save_day(t)-DATE '1970-01-01',ms,ms \
             FROM (SELECT t,floor(extract(epoch FROM t)*1000)::bigint AS ms \
                   FROM (SELECT TIMESTAMPTZ '2026-10-01T08:00:00Z'+$2*INTERVAL '1 day' AS t) d) s",
        )
        .bind(id(WORLD).as_slice())
        .bind(epoch)
        .execute(&pool)
        .await?;
        let mut tx = Type2Transaction::open(pool.begin().await?).await?;
        let newest = reset_epoch(&mut tx, &id(WORLD)).await.map_err(debug)?;
        tx.rollback().await?;
        assert_eq!(newest, epoch.to_string());
    }
    pool.close().await;
    eprintln!("POSTGRES_CASE_COMPLETED prey_epoch_order");
    Ok(())
}
