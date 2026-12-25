//! Signing trust follows the numerically newest recovery generation, also past 9.
use super::{Policy, register_trust};
use crate::bestiary_postgres_harness::{Database, TestResult, configured_admin, debug, runtime};

#[test]
fn bazaar_trust_binds_the_numerically_newest_recovery_generation_postgres() -> TestResult {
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
        .map_err(|_| "trust generation PostgreSQL thread")??;
    Ok(())
}

async fn exercise(admin: String) -> TestResult {
    let database = Database::create(admin, "trust_generation", &crate::GAME_MIGRATOR).await?;
    let result = newest_generations(&database.url).await;
    database.cleanup().await?;
    result
}

async fn newest_generations(url: &str) -> TestResult {
    let pool = sqlx::PgPool::connect(url).await?;
    for generation in 1..=11_i64 {
        sqlx::query(
            "INSERT INTO game_character_recovery_admissions(authority_scope_id,recovery_generation,recovery_event_id,predecessor_generation,predecessor_digest,issued_at,issuer_identity,reconciled_at) \
             VALUES('scope-1',$1,('10000000-0000-7000-8000-'||lpad($1::text,12,'0'))::uuid,$1-1, \
                    CASE WHEN $1>1 THEN decode(repeat('00',32),'hex') END,$1,'issuer-1',$1)",
        )
        .bind(generation)
        .execute(&pool)
        .await?;
        let newest = u64::try_from(generation)?;
        // The generation before the newest one is refused, the newest one is trusted.
        for (configured, trusted) in [(newest - 1, false), (newest, true)] {
            let policy = Policy {
                signing_trust_generation: Some(configured),
                signing_public_keys: [("order-1".to_owned(), "11".repeat(32))].into(),
                ..Policy::default()
            };
            let mut tx = pool.begin().await?;
            let actual = register_trust(&mut tx, &policy).await.map_err(debug)?;
            tx.rollback().await?;
            assert_eq!(actual, trusted, "configured {configured}, newest {newest}");
        }
    }
    pool.close().await;
    eprintln!("POSTGRES_CASE_COMPLETED trust_generation_order");
    Ok(())
}
