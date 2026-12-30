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

#[test]
fn poacher_population_selects_one_board_and_cry() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::scenario_thread::run_async(async move |_| {
        let h =
            fixture::Harness::create_with_admission_seed(admin, "population_news", false, false)
                .await?;
        super::scenario_thread::with_fixture(h, population_news).await
    })
}

async fn population_news(h: &fixture::Harness) -> TestResult {
    use fixture::debug;
    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = super::Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let fence = owner
        .current_quest_fence(deps.admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("current session")?
        .item_fence();
    let world = fence.runtime_scope.world_id();
    super::world_journey_day::publish(h, world, 1).await?;
    let board: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/world-changes/world-board.json"
    ))?;
    let cry: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/towncryer.json"
    ))?;
    for stage in [1, 2, 3, 3] {
        sqlx::query("UPDATE game_world_change_counters SET state=jsonb_set(state,'{stage}',to_jsonb($1::int)) WHERE world_id=encode($2,'hex')::uuid AND change_key='poacher_caves'").bind(stage).bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
        let lines = h
            .root
            .world_board_announcements(&authority, &h.node, fence, 1)
            .await
            .map_err(debug)?;
        let calls = h
            .root
            .towncryer_announcements(
                &authority,
                &h.node,
                fence.runtime_scope,
                fence.scope_ownership_generation,
                1,
            )
            .await?;
        for n in 1..=3 {
            let key = format!("poacher_caves/{n}");
            let notice = board["changes"][&key]
                .as_str()
                .ok_or("missing population notice")?;
            let call = cry["changes"][&key]
                .as_str()
                .ok_or("missing population cry")?;
            assert_eq!(
                lines.iter().filter(|line| line.as_ref() == notice).count(),
                usize::from(n == stage)
            );
            assert_eq!(
                calls.iter().filter(|line| **line == call).count(),
                usize::from(n == stage)
            );
        }
    }
    assert!(
        h.root
            .world_board_announcements(&authority, &h.node, fence, 2)
            .await
            .is_err()
    );
    assert!(
        h.root
            .towncryer_announcements(
                &authority,
                &h.node,
                fence.runtime_scope,
                fence.scope_ownership_generation,
                2
            )
            .await?
            .is_empty()
    );
    Ok(())
}
