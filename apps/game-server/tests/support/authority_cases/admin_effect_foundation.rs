use crate::bestiary_postgres_harness as fixture;

#[test]
fn adm4_authority_snapshot_install_is_absent() -> fixture::TestResult {
    run_case("adm4_authority_disabled", async |pool| {
        let (revision, inert, install_absent): (i64, bool, bool) = sqlx::query_as(
            "SELECT revision,
                    environment IS NULL AND grants = '[]'::jsonb,
                    to_regprocedure('game_admin_replace_effect_authority(text,bigint,jsonb)') IS NULL
             FROM admin_effect_authority WHERE singleton",
        )
        .fetch_one(pool)
        .await?;
        assert_eq!((revision, inert, install_absent), (0, true, true));
        let Err(error) = sqlx::query(
            "UPDATE admin_effect_authority SET revision=1, environment='staging' WHERE singleton",
        )
        .execute(pool)
        .await
        else {
            return Err("revision zero must be enforced by the schema".into());
        };
        assert_eq!(
            error.as_database_error().and_then(|error| error.code()).as_deref(),
            Some("23514")
        );
        let owner_installed: bool = sqlx::query_scalar(
            "SELECT game_admin_set_effect_owner('global','test-agent',1)",
        )
        .fetch_one(pool)
        .await?;
        assert!(!owner_installed);
        Ok(())
    })
}

fn run_case(
    tag: &'static str,
    case: impl AsyncFnOnce(&sqlx::PgPool) -> fixture::TestResult + Send + 'static,
) -> fixture::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let harness = fixture::Harness::create(admin, tag, true).await?;
                    let result = case(&harness.pool).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "admin authority test thread panicked")?
        .map_err(Into::into)
}
