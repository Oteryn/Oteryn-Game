use crate::item_transfer_postgres_cases::{Database, TestResult, configured_admin, debug, runtime};
use std::process::Command;

#[test]
fn game_migrate_records_house_eviction_ban_at_allocated_version() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    let migrations = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let (database, mut connection) =
                        Database::create_unmigrated(admin, "house_eviction_ban").await?;
                    let result: TestResult<Vec<(i64, bool)>> = async {
                        // A nextest archive runs away from the build directory; nextest names
                        // the extracted binary at run time.
                        let migrator = std::env::var_os("NEXTEST_BIN_EXE_oteryn-game-migrate")
                            .unwrap_or_else(|| env!("CARGO_BIN_EXE_oteryn-game-migrate").into());
                        let output = Command::new(migrator)
                            .env_remove("OTERYN_LOG")
                            .env("OTERYN_GAME_MIGRATION_DATABASE_URL", &database.url)
                            .output()?;
                        if !output.status.success() {
                            return Err(
                                format!("game migrator exited with {}", output.status).into()
                            );
                        }
                        Ok(sqlx::query_as(
                            "SELECT version, success FROM _sqlx_migrations \
                         WHERE description = 'house eviction ban' ORDER BY version",
                        )
                        .fetch_all(&mut connection)
                        .await?)
                    }
                    .await;
                    database.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "house eviction ban migration worker failed")??;
    assert_eq!(migrations, [(3936, true)]);
    Ok(())
}
