//! RELEASE-VERSIONING-2026-12-23 §7.1: a node names a database whose migrations are not its own
//! before registration, in both directions, and serves it again once they match.

use crate::bestiary_postgres_harness::{self as fixture, Database, TestResult};
use crate::durability::{DurabilityRoot, SchemaCompatibility};
use crate::node::serve::BootError;
use crate::node::{StartupError, require_ready};
use oteryn_gameplay_durability::GAME_MIGRATOR;
use sqlx::Connection;

/// The refusal of a fresh node on `database`: what `connect_root` returns at the Database step.
async fn refusal(database: &Database) -> TestResult<StartupError> {
    let root = DurabilityRoot::connect_test_runtime(&database.url)?;
    match require_ready(&root).await {
        Err(error) => Ok(error),
        Ok(()) => Err("the node accepted the database".into()),
    }
}

#[test]
fn a_node_names_an_older_and_a_newer_database_and_serves_its_own() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    fixture::runtime()?.block_on(async {
        let database = Database::create(admin, "boot_schema_mismatch", &GAME_MIGRATOR).await?;
        let expected = GAME_MIGRATOR
            .iter()
            .map(|migration| migration.version)
            .max()
            .ok_or("no migrations")?;
        let mut owner = sqlx::PgConnection::connect(&database.url).await?;

        // Two newer rows: the refusal names the newest, not the first unknown one.
        sqlx::query(
            "INSERT INTO _sqlx_migrations(version,description,success,checksum,execution_time) \
             SELECT version + step, 'later release', true, checksum, 0 \
             FROM _sqlx_migrations, generate_series(1,2) step WHERE version = $1",
        )
        .bind(expected)
        .execute(&mut owner)
        .await?;
        let newer = refusal(&database).await?;
        assert_eq!(
            newer,
            StartupError::Schema(SchemaCompatibility::Newer {
                applied: expected + 2,
                expected
            })
        );
        assert!(newer.to_string().contains(&(expected + 2).to_string()));
        let boot = BootError::from(newer);
        assert_eq!((boot.code().number, boot.exit_code()), (2016, 22));

        sqlx::query("DELETE FROM _sqlx_migrations WHERE version > $1")
            .bind(expected)
            .execute(&mut owner)
            .await?;
        require_ready(&DurabilityRoot::connect_test_runtime(&database.url)?).await?;

        let applied: i64 = sqlx::query_scalar(
            "WITH newest AS (DELETE FROM _sqlx_migrations WHERE version = $1) \
             SELECT max(version) FROM _sqlx_migrations WHERE version < $1",
        )
        .bind(expected)
        .fetch_one(&mut owner)
        .await?;
        assert_eq!(
            refusal(&database).await?,
            StartupError::Schema(SchemaCompatibility::Older { applied, expected })
        );

        owner.close().await?;
        database.cleanup().await
    })
}
