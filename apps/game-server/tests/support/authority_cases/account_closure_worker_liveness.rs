use crate::bestiary_postgres_harness::{Harness, TestResult, debug, runtime};
use sqlx::types::Uuid;

/// Only an absent admin URL skips the case; a URL that is not Unicode is an error.
fn admin_url() -> TestResult<Option<String>> {
    match std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") {
        Ok(admin) => Ok(Some(admin)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[test]
fn account_closure_worker_preserves_held_audit_and_expires_successor() -> TestResult {
    let Some(admin) = admin_url()? else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "closure_audit_liveness", true).await?;
                    let result = exercise(&h).await;
                    let cleanup = h.cleanup().await;
                    result.and(cleanup)
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "closure audit liveness scenario panicked")?
        .map_err(Into::into)
}

async fn exercise(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let now: i64 = sqlx::query_scalar("SELECT game_account_closure_now()*1000")
        .fetch_one(&h.pool)
        .await?;
    let held = insert_expired_event(h, now - 2_000).await?;
    sqlx::query("SELECT game_account_closure_hold_audit($1,'closure-audit-fixture','retention')")
        .bind(held)
        .execute(&h.pool)
        .await?;
    let valid = insert_expired_event(h, now - 1_000).await?;

    let observed = async || -> TestResult<Vec<(Uuid, bool)>> {
        Ok(sqlx::query_as(
            "SELECT event_id,legal_hold FROM game_account_closure_audit_outbox
             WHERE event_id IN ($1,$2) ORDER BY expires_at,event_id",
        )
        .bind(held)
        .bind(valid)
        .fetch_all(&h.pool)
        .await?)
    };
    assert_eq!(observed().await?, [(held, true), (valid, false)]);
    for _ in 0..4 {
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            h.root.next_account_closure_publication(
                &authority,
                &h.node,
                "oteryn:character-authority:primary",
            ),
        )
        .await??;
        assert_eq!(observed().await?, [(held, true)]);
    }
    Ok(())
}

async fn insert_expired_event(h: &Harness, expired_at: i64) -> TestResult<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO game_account_closure_audit_outbox
           (event_id,transaction_id,operation_id,envelope,payload,payload_sha256,occurred_at,expires_at)
         VALUES(uuidv7(),uuidv7(),uuidv7(),'audit'::bytea,'payload'::bytea,
                sha256('payload'::bytea),$1-7776000000,$1)
         RETURNING event_id",
    )
    .bind(expired_at)
    .fetch_one(&h.pool)
    .await?)
}
