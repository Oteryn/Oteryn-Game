//! 5223: hand-in custody is read by key and refuses everything the inventory walk refused.
use crate::item_transfer_postgres_cases::{Harness, TestResult, configured_admin, debug, runtime};

#[test]
fn quest_hand_in_keeps_every_custody_refusal() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async move {
                let harness = Harness::create(admin, "quest_hand_in_custody")
                    .await
                    .map_err(debug)?;
                let result = exercise(&harness).await.map_err(debug);
                harness.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "quest hand-in custody worker failed")?
        .map_err(Into::into)
}

async fn exercise(harness: &Harness) -> TestResult {
    // The script raises on the first wrong answer and rolls its rows back.
    sqlx::raw_sql(include_str!("quest_hand_in_custody.sql"))
        .execute(&harness.pool)
        .await?;
    eprintln!("QUEST_HAND_IN_CUSTODY_CASES_PASSED");
    let indexed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pg_index i
            JOIN pg_attribute a ON a.attrelid=i.indrelid AND a.attnum=i.indkey[0]
          WHERE i.indrelid='game_quest_callback_consumptions'::regclass
            AND a.attname='item_instance_id' AND i.indpred IS NULL AND i.indisvalid)",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert!(indexed, "item guards find a hand-in receipt by its item");
    Ok(())
}
