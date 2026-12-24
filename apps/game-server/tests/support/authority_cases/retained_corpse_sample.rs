//! 5236: a corpse sample commits with its tool kept, and only against the tool that was used.
use crate::item_transfer_postgres_cases::{Harness, TestResult, configured_admin, debug, runtime};
use oteryn_gameplay_quests::quest::{loader, reward_callbacks};

#[test]
fn a_corpse_sample_keeps_its_tool_and_refuses_every_other_proof() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async move {
                let harness = Harness::create(admin, "retained_corpse_sample")
                    .await
                    .map_err(debug)?;
                let result = exercise(&harness).await.map_err(debug);
                harness.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "retained corpse sample worker failed")?
        .map_err(Into::into)
}

async fn exercise(harness: &Harness) -> TestResult {
    // The plans the reward writer stores for the declared samples, not copies of them.
    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = reward_callbacks::load_for(loaded.catalogue())?;
    let mut connection = harness.pool.acquire().await?;
    for (setting, key) in [
        (
            "oteryn.sample_plan",
            "oteryn:quest-reward/questpc7-blood-brothers-ashes-arthei",
        ),
        (
            "oteryn.cage_plan",
            "oteryn:quest-reward/spirithunters/sample-ghost-5993",
        ),
    ] {
        let sample = callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or("declared sample")?;
        sqlx::query("SELECT set_config($1,$2,false)")
            .bind(setting)
            .bind(reward_callbacks::durable_plan(sample)?.to_string())
            .execute(&mut *connection)
            .await?;
    }
    // The script raises on the first wrong answer.
    sqlx::raw_sql(include_str!("retained_corpse_sample.sql"))
        .execute(&mut *connection)
        .await?;
    eprintln!("RETAINED_CORPSE_SAMPLE_CASES_PASSED");
    Ok(())
}
