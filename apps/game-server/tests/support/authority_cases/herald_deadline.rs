use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug};

#[test]
fn herald_defeat_trigger_keeps_original_deadline() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "herald_deadline", true).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "Herald deadline PostgreSQL worker failed")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    // Exercise the installed update trigger on the production row type without
    // creating an unrelated handoff, catalogue publication or player lease.
    sqlx::raw_sql(
        "CREATE TEMP TABLE victory AS SELECT * FROM game_boss_room_activities WITH NO DATA;
      INSERT INTO victory (boss_key,boss_creature_key,state,opened_at,deadline,after_kill_ms)
      VALUES ('oteryn:boss.herald_of_fire','oteryn:creature.herald_of_fire',1,0,900000,60000),
             ('oteryn:boss.anomaly','oteryn:creature.anomaly',1,0,900000,60000);
      CREATE TRIGGER victory_guard BEFORE UPDATE ON victory
        FOR EACH ROW EXECUTE FUNCTION game_boss_room_runtime_guard();",
    )
    .execute(&mut *tx)
    .await?;
    let update = "UPDATE victory SET state=2,terminal_at=800000,exit_deadline=$1,defeat_id=gen_random_uuid() WHERE boss_key=$2";
    for (boss, expected, refused) in [
        ("oteryn:boss.herald_of_fire", 900000_i64, 860000_i64),
        ("oteryn:boss.anomaly", 860000, 900000),
    ] {
        sqlx::query("SAVEPOINT before_refusal")
            .execute(&mut *tx)
            .await?;
        let error = sqlx::query(update)
            .bind(refused)
            .bind(boss)
            .execute(&mut *tx)
            .await
            .expect_err("incorrect timeout accepted");
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("23514")
        );
        sqlx::query("ROLLBACK TO SAVEPOINT before_refusal")
            .execute(&mut *tx)
            .await?;
        assert_eq!(
            sqlx::query(update)
                .bind(expected)
                .bind(boss)
                .execute(&mut *tx)
                .await?
                .rows_affected(),
            1
        );
    }
    tx.rollback().await?;
    Ok(())
}
