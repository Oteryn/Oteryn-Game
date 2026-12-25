//! 5235: the escort of Noodles commits with the collar kept, and only against its own action.
use crate::item_transfer_postgres_cases::{Harness, TestResult, configured_admin, debug, runtime};
use oteryn_gameplay_quests::quest::{loader, reward_callbacks};

const ESCORT: &str = "oteryn:quest-reward/worldchg-m31/noodles_is_gone/escort";

#[test]
fn noodles_escort_keeps_its_collar_and_refuses_every_other_proof() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async move {
                let harness = Harness::create(admin, "noodles_escort_collar")
                    .await
                    .map_err(debug)?;
                let result = exercise(&harness).await.map_err(debug);
                harness.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "noodles escort collar worker failed")?
        .map_err(Into::into)
}

async fn exercise(harness: &Harness) -> TestResult {
    // The plan the reward writer stores for the declared escort, not a copy of it.
    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = reward_callbacks::load_for(loaded.catalogue())?;
    let escort = callbacks
        .iter()
        .find(|callback| callback.key == ESCORT)
        .ok_or("declared escort")?;
    let plan = reward_callbacks::durable_plan(escort)?;
    let mut connection = harness.pool.acquire().await?;
    sqlx::query("SELECT set_config('oteryn.escort_plan',$1,false)")
        .bind(plan.to_string())
        .execute(&mut *connection)
        .await?;
    // The script raises on the first wrong answer.
    sqlx::raw_sql(include_str!("noodles_escort_collar.sql"))
        .execute(&mut *connection)
        .await?;
    eprintln!("NOODLES_ESCORT_COLLAR_CASES_PASSED");
    Ok(())
}
