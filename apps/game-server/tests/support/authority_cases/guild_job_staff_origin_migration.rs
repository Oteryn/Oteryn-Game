//! Upgrade over existing Guild start rows, then the only two reason 4 forms that remain.
use crate::item_transfer_postgres_cases::{Database, TestResult, configured_admin, debug, runtime};
use oteryn_gameplay_durability::GAME_MIGRATOR;
use sqlx::Connection;

const MIGRATION: i64 = 5216;
const STAFF_GUILD: &str = "01890000-0000-7000-8000-000000000001";
const VICE_GUILD: &str = "01890000-0000-7000-8000-000000000002";
const OPEN_GUILD: &str = "01890000-0000-7000-8000-000000000003";
const WORLD: &str = "01890000-0000-7000-8000-000000000004";
const STAFF_JOB: &str = "01890000-0000-7000-8000-000000000005";
const INSERT: &str = "INSERT INTO game_guild_job_checkpoints(guild_id,step,world_id,reason,previous_revision,revision,occurred_at,staff_operation_id)
    VALUES($1::uuid,1,$2::uuid,$3,1,2,floor(extract(epoch FROM transaction_timestamp())*1000)::bigint,$4::uuid)";
const ROWS: &str = "SELECT guild_id::text,reason,staff_operation_id::text,occurred_at
    FROM game_guild_job_checkpoints ORDER BY guild_id";
type Row = (String, i16, Option<String>, i64);

#[test]
fn guild_job_staff_origin_upgrades_existing_staff_rows_and_refuses_mixed_forms() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime().map_err(debug)?.block_on(async {
                let (database, mut connection) =
                    Database::create_unmigrated(admin, "guild_staff_origin").await?;
                let result = exercise(&mut connection).await;
                connection.close().await?;
                database.cleanup().await?;
                result
            })
            .map_err(debug)
        })?
        .join()
        .map_err(|_| "Guild staff origin upgrade worker failed")?
        .map_err(Into::into)
}

async fn exercise(connection: &mut sqlx::PgConnection) -> TestResult {
    GAME_MIGRATOR.run_to(MIGRATION - 1, &mut *connection).await?;
    // Retained rows of earlier starts; their ADM job and roster do not matter to the upgrade.
    let mut tx = connection.begin().await?;
    sqlx::raw_sql("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (guild, name, state) in [
        (STAFF_GUILD, "Staff Guild", 3_i16),
        (VICE_GUILD, "Vice Guild", 3),
        (OPEN_GUILD, "Open Guild", 2),
    ] {
        sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,vice_deficit_since,revision,created_at) VALUES($1::uuid,$2::uuid,$3,$4,9999999999999,NULL,1,1)")
            .bind(guild).bind(WORLD).bind(name).bind(state).execute(&mut *tx).await?;
    }
    for (guild, reason, staff) in [
        (STAFF_GUILD, 4_i16, Some(STAFF_JOB)),
        (VICE_GUILD, 2, None),
    ] {
        sqlx::query(INSERT)
            .bind(guild)
            .bind(WORLD)
            .bind(reason)
            .bind(staff)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let before: Vec<Row> = sqlx::query_as(ROWS).fetch_all(&mut *connection).await?;
    assert_eq!(before.len(), 2);

    GAME_MIGRATOR.run(&mut *connection).await?;
    let after: Vec<Row> = sqlx::query_as(ROWS).fetch_all(&mut *connection).await?;
    assert_eq!(after, before);

    let native = "Guild job requires its due locked Guild and exact database time";
    let staff = "staff Guild start lacks its authorized job";
    for (reason, job, message) in [
        // Reason 4 without a job is the Premium deficit, and this Guild has none.
        (4_i16, None, native),
        // A job reference always needs its authorized ADM job, whatever the reason.
        (4, Some(STAFF_JOB), staff),
        (1, Some(STAFF_JOB), staff),
        (2, Some(STAFF_JOB), staff),
        (3, Some(STAFF_JOB), staff),
    ] {
        assert_eq!(
            refusal(&mut *connection, reason, job, false).await?.1,
            message,
            "reason {reason} job {job:?}"
        );
    }
    // The row constraint refuses a mixed form by itself, without the start guard.
    for reason in 1..=3 {
        assert_eq!(
            refusal(&mut *connection, reason, Some(STAFF_JOB), true)
                .await?
                .0
                .as_deref(),
            Some("game_guild_job_staff_origin"),
        );
    }
    let unchanged: Vec<Row> = sqlx::query_as(ROWS).fetch_all(&mut *connection).await?;
    assert_eq!(unchanged, before);
    Ok(())
}

/// The constraint name and message that refuse one start row of the open Guild.
async fn refusal(
    connection: &mut sqlx::PgConnection,
    reason: i16,
    job: Option<&str>,
    without_guards: bool,
) -> TestResult<(Option<String>, String)> {
    let mut tx = connection.begin().await?;
    if without_guards {
        sqlx::raw_sql("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
    }
    let error = sqlx::query(INSERT)
        .bind(OPEN_GUILD)
        .bind(WORLD)
        .bind(reason)
        .bind(job)
        .execute(&mut *tx)
        .await
        .err()
        .ok_or("mixed Guild start accepted")?;
    let error = error.as_database_error().ok_or("not a database error")?;
    let refused = (
        error.constraint().map(str::to_owned),
        error.message().to_owned(),
    );
    tx.rollback().await?;
    Ok(refused)
}
