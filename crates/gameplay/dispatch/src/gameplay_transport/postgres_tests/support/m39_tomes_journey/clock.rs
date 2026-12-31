//! One fixed time for the two independent validators in this disposable Harness.
//! Only the source of time changes. No track, receipt or predicate is edited.
use super::*;

pub(crate) async fn project(h: &Harness, now: i64) -> TestResult {
    // The harness owns an isolated database. Qualify the helper explicitly because
    // the installed reward validator pins its search path.
    let mut tx = h.pool.begin().await?;
    let schema: String = sqlx::query_scalar("SELECT quote_ident(current_schema())")
        .fetch_one(&mut *tx)
        .await?;
    let clock = format!("{schema}.fixture_tome_seconds()");
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE OR REPLACE FUNCTION {clock} RETURNS numeric LANGUAGE sql STABLE AS 'SELECT {now}::numeric'")))
        .execute(&mut *tx).await?;
    let body: String = sqlx::query_scalar("SELECT pg_get_functiondef('game_quest_reward_effects_valid(jsonb,text[],bigint[],bigint[])'::regprocedure)")
        .fetch_one(&mut *tx).await?;
    if !body.contains(&clock) {
        let sample = "floor(extract(epoch FROM transaction_timestamp()))";
        assert_eq!(body.matches(sample).count(), 1);
        sqlx::query(sqlx::AssertSqlSafe(body.replace(sample, &clock)))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn start(h: &Harness) -> TestResult {
    let now = h.root.read_quest_clock().await?;
    h.root.set_test_quest_clock(now)?;
    project(h, now).await
}

pub(crate) async fn advance(h: &Harness, seconds: i64) -> TestResult {
    let track = format!("{FRONTIER}last_tome_delivery");
    let saved = stage(h, &track).await?.ok_or("delivery timestamp")?;
    let now = h.root.advance_test_quest_clock(seconds)?;
    project(h, now).await?;
    assert_eq!(stage(h, &track).await?, Some(saved));
    Ok(())
}
