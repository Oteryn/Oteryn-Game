use super::{Database, TestResult};
use sqlx::{Connection, PgConnection};

const INK_SWORD: &str = "oteryn:proficiency-shaping.tibia.p371";
const MIGRATION: &str = include_str!("../../../migrations/3868_ink_sword_proficiency_shaping.sql");

#[test]
fn ink_sword_migration_preserves_active_r1_and_reapplies_cleanly() -> TestResult {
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
    receive.recv_timeout(std::time::Duration::from_secs(120))??;
    Ok(())
}

async fn run(admin: String) -> TestResult {
    // 0575 is the source of the r1 activation set. 0915 upgrades that set
    // independently, so use the historical r1 ledger to test 3868's scope.
    let database = Database::create_at(admin, "ink_sword_shaping", Some(575)).await?;
    let result = exercise(&database.url).await;
    let cleanup = database.cleanup().await;
    result?;
    cleanup
}

async fn exercise(url: &str) -> TestResult {
    let mut connection = PgConnection::connect(url).await?;
    let r1 = oteryn_gameplay_content::content::import_retired_proficiency_shaping_r1()?;
    let mut expected: Vec<_> = r1
        .definition_vocations
        .keys()
        .filter_map(|key| key.strip_prefix("oteryn:proficiency."))
        .map(|key| format!("oteryn:proficiency-shaping.{key}"))
        .filter(|key| key != INK_SWORD)
        .map(|key| (key, "shaping-r1".to_owned(), true))
        .collect();
    expected.sort_unstable();
    let original_count = expected.len();
    assert_eq!(original_count + 1, r1.definition_vocations.len());
    assert_eq!(revisions(&mut connection).await?, expected);

    expected.extend([
        (INK_SWORD.to_owned(), "shaping-r1".to_owned(), false),
        (INK_SWORD.to_owned(), "shaping-r2".to_owned(), true),
    ]);
    expected.sort_unstable();

    for application in 1..=2 {
        let mut transaction = connection.begin().await?;
        sqlx::raw_sql(MIGRATION).execute(&mut *transaction).await?;
        assert_eq!(
            revisions(&mut transaction).await?,
            expected,
            "application {application}"
        );
        transaction.commit().await?;
    }
    connection.close().await?;
    eprintln!(
        "POSTGRES_COMPLETED ink_sword_shaping: {original_count} active r1 definitions, Ink Sword active r2, 2 applications"
    );
    Ok(())
}

async fn revisions(connection: &mut PgConnection) -> TestResult<Vec<(String, String, bool)>> {
    Ok(sqlx::query_as(
        "SELECT shaping_key, shaping_revision, active
         FROM game_proficiency_shaping_revisions
         ORDER BY shaping_key COLLATE \"C\", shaping_revision COLLATE \"C\"",
    )
    .fetch_all(connection)
    .await?)
}
