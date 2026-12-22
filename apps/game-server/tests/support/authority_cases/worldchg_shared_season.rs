use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::changes::seasonal::BossDeath;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
};
use crate::foundation::{ChannelId, CharacterId, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use oteryn_gameplay_world_change::owner::seasonal::seasons;

#[test]
fn worldchg_postgres_shared_season_retains_distinct_bosses_and_participants() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "worldchg_shared_season", false).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "shared seasonal world-change PG thread failed")?
        .map_err(Into::into)
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let season = seasons().first().ok_or("season")?;
    let scope = fixture::scope()?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let world = scope.world_id();
    let second = ChannelId::decode(&fixture::id(84)).map_err(fixture::debug)?;
    let other = RuntimeScopeRefV1::channel(world, second);
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice()).bind(second.as_bytes().as_slice()).execute(&h.pool).await?;
    assert!(matches!(
        h.writer.submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([84; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(fixture::debug)?,
            command: AssignmentCommand::Assign { scope: other, target: h.node.fact() },
        }).await.map_err(fixture::debug)?,
        AssignmentOutcome::Committed(_)
    ));
    fixture::publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, other).await?;
    let character =
        CharacterId::decode(&fixture::id(fixture::CHARACTER)).map_err(fixture::debug)?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(fixture::debug)?;
    let year = 2025;
    let at_ms: i64 = sqlx::query_scalar("SELECT (extract(epoch FROM make_timestamptz($1,$2,$3,10,1,0,'Europe/Berlin'))*1000)::bigint")
        .bind(year).bind(i32::from(season.month)).bind(i32::from(season.first_day))
        .fetch_one(&h.pool).await?;
    let phase = season.phases.first().ok_or("opening phase")?;
    let first = BossDeath {
        season,
        cohort_year: u64::try_from(year)?,
        phase: 0,
        boss: phase.bosses.first().ok_or("opening boss")?.clone(),
        at_ms,
        participants: vec![character],
    };
    let credit = async |scope, death| h.root.credit_seasonal_boss(&authority, &h.node, scope, generation, death).await;
    assert!(credit(scope, first.clone()).await?);
    assert!(!credit(other, first.clone()).await?);
    assert!(!credit(other, BossDeath { cohort_year: first.cohort_year + 1, ..first.clone() }).await?);
    for boss in &phase.bosses[1..] {
        assert!(credit(other, BossDeath { boss: boss.clone(), ..first.clone() }).await?);
    }
    let (phase_after, participants): (i32, i64) = sqlx::query_as(
        "SELECT (s.progress->>'phase')::integer, count(*)
         FROM game_world_change_seasons s JOIN game_world_change_season_participants p
         USING(world_id, season_key, season_year) WHERE s.season_key=$1 AND s.season_year=$2
         GROUP BY s.progress",
    ).bind(&season.key).bind(year).fetch_one(&h.pool).await?;
    assert_eq!((phase_after, participants), (1, 1));
    Ok(())
}
