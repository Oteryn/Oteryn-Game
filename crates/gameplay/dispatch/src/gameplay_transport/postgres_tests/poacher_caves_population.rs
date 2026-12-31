use super::{TestResult, fixture};

#[test]
fn poacher_caves_constraint_preserves_the_shared_breach_counter() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        let h = fixture::Harness::create_with_admission_seed(admin, "poacher_breach", false, false)
            .await?;
        let result =
            async {
                let world = fixture::fence(1)?.runtime_scope.world_id();
                super::worldchg_trader_fixtures::day(&h, world, 1).await?;
            let mut tx = h.pool.begin().await?;
                for (key, stage) in [("nimmersatts_lair", 0), ("poacher_caves", 1)] {
                    let inserted = sqlx::query(
                    "INSERT INTO game_world_change_counters(world_id,change_key,reset_epoch,state)
                     SELECT world_id,$2,reset_epoch,
                            jsonb_build_object('epoch',reset_epoch,'entered_epoch',reset_epoch,
                            'stage',$3::int,'phase_version',1,'credit_generation',1,'revision',1,
                            'counts',jsonb_build_array(0,0,0),'condition',false,'deadline_ms',NULL)
                     FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid
                     ON CONFLICT (world_id,change_key) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch,state=EXCLUDED.state",
                ).bind(world.as_bytes().as_slice()).bind(key).bind(stage)
                 .execute(&mut *tx).await?;
                    assert_eq!(inserted.rows_affected(), 1, "{key}");
                }
                tx.rollback().await?;
                TestResult::Ok(())
            }
            .await;
        h.cleanup().await?;
        result
    })
}
