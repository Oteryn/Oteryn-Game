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

/// A sample with a drawn bundle and a waiting time: the database takes the plan of a later
/// harvest only after the wait, and each harvest has its own mint claim.
async fn harvest_repeats_after_its_wait(
    connection: &mut sqlx::PgConnection,
    callbacks: &[reward_callbacks::RewardCallback],
) -> TestResult {
    let mut harvest = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-reward/questpc7-blood-brothers-ashes-arthei")
        .ok_or("declared sample")?
        .clone();
    harvest.storage.retain(|state| state.preserve);
    harvest.per_occurrence_mint = true;
    harvest.uniform_rewards = true;
    harvest.weighted_rewards = vec![reward_callbacks::WeightedReward {
        chance: 1,
        reward: harvest.give.clone().ok_or("sample reward")?,
    }];
    let mut plan = reward_callbacks::durable_plan(&harvest)?;
    plan["state_ops"] = serde_json::json!([{
        "track": "oteryn:quest-progress/case/harvested_at",
        "from": {"kind": "elapsed_at_least", "seconds": 14_400},
        "effect": {"kind": "set_now"}
    }]);
    let stage = harvest.storage.first().ok_or("sample stage")?;
    for (achievement, ago, wanted) in [
        (None, 14_400_i64, true),
        (None, 14_399, false),
        // An achievement belongs to the first harvest, which is no occurrence.
        (Some("oteryn:achievement/case"), 14_400, false),
    ] {
        plan["achievement"] = serde_json::json!(achievement);
        let accepted: bool = sqlx::query_scalar(
            "SELECT game_quest_reward_occurrence_effects_valid($1,ARRAY[$2,$3],
                ARRAY[$4,clock.now-$5],ARRAY[$4,clock.now])
             FROM (SELECT floor(extract(epoch FROM transaction_timestamp()))::bigint AS now) clock",
        )
        .bind(&plan)
        .bind(&stage.track)
        .bind("oteryn:quest-progress/case/harvested_at")
        .bind(stage.minimum)
        .bind(ago)
        .fetch_one(&mut *connection)
        .await?;
        assert_eq!(accepted, wanted, "{achievement:?} after {ago} seconds");
    }
    let claims: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT game_quest_reward_mint_claim_key(
            '00000002-0000-7000-8000-000000000001','00000008-0000-7000-8000-000000000001',
            command,$1,$2))
         FROM unnest(ARRAY[1,2,2]::numeric[]) command",
    )
    .bind(&harvest.key)
    .bind(&plan)
    .fetch_one(&mut *connection)
    .await?;
    assert_eq!(
        claims, 2,
        "a repeated command has the claim of its first run"
    );
    Ok(())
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
    harvest_repeats_after_its_wait(&mut connection, &callbacks).await?;
    eprintln!("RETAINED_CORPSE_SAMPLE_CASES_PASSED");
    Ok(())
}
