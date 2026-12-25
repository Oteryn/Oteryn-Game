//! Runtime boss room reads keep their row locks without UPDATE grants.
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug, id};

const BOSS: &str = "oteryn:boss.runtime-read-lock-fixture";

#[test]
fn runtime_locks_boss_room_catalogue_and_publication_reads_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "boss_room_read_locks", true).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "boss room read lock PostgreSQL worker failed")??;
    Ok(())
}

fn sql_state(result: &Result<sqlx::postgres::PgRow, sqlx::Error>) -> Option<String> {
    result
        .as_ref()
        .err()
        .and_then(sqlx::Error::as_database_error)
        .and_then(sqlx::error::DatabaseError::code)
        .map(|code| code.into_owned())
}

async fn exercise(h: &Harness) -> TestResult {
    sqlx::query(
        "INSERT INTO game_boss_room_catalogue
         (boss_key,content_revision,boss_creature_key,minimum_players,maximum_players,
          minimum_level,cooldown_seconds,time_limit_seconds,lever_positions,
          room_template_key,reward_key,enabled)
         VALUES($1,'fixture','oteryn:creature.fixture',1,1,1,1,1,'[]','fixture','fixture',true)",
    )
    .bind(BOSS)
    .execute(&h.pool)
    .await?;

    let mut runtime = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *runtime)
        .await?;
    // The direct locking read needs an UPDATE grant runtime does not hold.
    sqlx::query("SAVEPOINT direct_read")
        .execute(&mut *runtime)
        .await?;
    let direct = sqlx::query(
        "SELECT content_revision FROM game_boss_room_catalogue WHERE boss_key=$1 FOR SHARE",
    )
    .bind(BOSS)
    .fetch_one(&mut *runtime)
    .await;
    assert_eq!(sql_state(&direct).as_deref(), Some("42501"), "{direct:?}");
    sqlx::query("ROLLBACK TO SAVEPOINT direct_read")
        .execute(&mut *runtime)
        .await?;

    // The difficulty window and the legacy room fallback read the catalogue.
    for unpublished_only in [false, true] {
        let revision: Option<String> = sqlx::query_scalar(
            "SELECT content_revision FROM game_boss_room_catalogue_read_locked($1,$2)",
        )
        .bind(BOSS)
        .bind(unpublished_only)
        .fetch_optional(&mut *runtime)
        .await?;
        assert_eq!(revision.as_deref(), Some("fixture"));
    }
    // The scoped room definition reads its exact publication.
    let published: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT boss_key FROM game_boss_room_publication_read_locked(
           encode($1,'hex')::uuid,$2,'fixture',$3,$3,$3))",
    )
    .bind(id(fixture::WORLD).as_slice())
    .bind(BOSS)
    .bind([1_u8; 32].as_slice())
    .fetch_one(&mut *runtime)
    .await?;
    assert!(!published);
    let can_update: bool = sqlx::query_scalar(
        "SELECT has_any_column_privilege(current_user,'game_boss_room_catalogue','UPDATE')
             OR has_any_column_privilege(current_user,'game_boss_room_publications','UPDATE')",
    )
    .fetch_one(&mut *runtime)
    .await?;
    assert!(!can_update, "runtime must stay without boss room UPDATE");

    // The runtime read holds the catalogue row against a concurrent writer.
    let mut writer = h.pool.begin().await?;
    let blocked = sqlx::query(
        "SELECT 1 FROM game_boss_room_catalogue WHERE boss_key=$1 FOR UPDATE NOWAIT",
    )
    .bind(BOSS)
    .fetch_one(&mut *writer)
    .await;
    assert_eq!(sql_state(&blocked).as_deref(), Some("55P03"), "{blocked:?}");
    writer.rollback().await?;
    runtime.rollback().await?;

    for signature in [
        "game_boss_room_catalogue_read_locked(text,boolean)",
        "game_boss_room_publication_read_locked(uuid,text,text,bytea,bytea,bytea)",
    ] {
        let grants: (bool, bool) = sqlx::query_as(
            "SELECT has_function_privilege('oteryn_game_runtime',p.oid,'EXECUTE'),
                    EXISTS(SELECT 1 FROM aclexplode(p.proacl) a
                           WHERE a.grantee=0 AND a.privilege_type='EXECUTE')
             FROM pg_proc p WHERE p.oid=$1::regprocedure",
        )
        .bind(signature)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(grants, (true, false), "{signature}");
    }
    println!("boss room runtime read locks: assertions reached");
    Ok(())
}
