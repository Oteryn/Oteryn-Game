//! A native World-use occurrence advances the shared phase once, at server save.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::changes::counters::{CounterKind, Credit, CreditEvent, CreditOutcome};
use crate::foundation::{CharacterId, ScopeOwnershipGeneration};

#[test]
fn roshamuul_campaign_credit_replays_and_opens_after_server_save() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(fixture::debug)?.block_on(async {
                let harness = fixture::Harness::create(admin, "roshamuul_campaign", false).await?;
                let result = exercise(&harness).await;
                harness.cleanup().await?;
                result
            }).map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "Roshamuul campaign test thread failed")?
        .map_err(Into::into)
}

async fn exercise(harness: &fixture::Harness) -> fixture::TestResult {
    let scope = fixture::scope()?;
    let world = scope.world_id();
    let world_bytes = world.as_bytes().as_slice();
    for epoch in 1..=2_i64 {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')")
            .bind(world_bytes).bind(epoch).bind([7u8; 32].as_slice()).execute(&harness.pool).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world_bytes)
        .execute(&harness.pool)
        .await?;
    let day = harness.root.world_changes(world, 1).await?.ok_or("first save")?;
    let seal = harness.recovery.seal_current().map_err(fixture::debug)?;
    let authority = harness.root.open_character_authority(&seal).await.map_err(fixture::debug)?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let character = CharacterId::decode(&fixture::id(fixture::CHARACTER)).map_err(fixture::debug)?;
    let kind = CounterKind::Roshamuul;
    let [threshold, _] = kind.cooperative_goals().ok_or("campaign goals")?;
    let event = |serial: u64, lane| CreditEvent {
        source_kind: 2,
        occurrence: [world_bytes, &serial.to_be_bytes()].concat(),
        credits: vec![(kind, Credit::Task(lane))],
        counter_generations: day.counter_generations,
        occurred_at_ms: 100,
        character: Some(character),
    };
    let submit = |event| {
        harness.root.credit_world_change_event(&authority, &harness.node, scope, generation, 1, event)
    };
    assert_eq!(submit(event(0, 1)).await?, CreditOutcome::Refused);
    for serial in 1..=threshold {
        assert_eq!(submit(event(serial, 0)).await?, CreditOutcome::Applied { phase_changed: false });
    }
    assert_eq!(submit(event(threshold, 0)).await?, CreditOutcome::AlreadyApplied);
    let before = harness.root.world_changes(world, 1).await?.ok_or("delivery projection")?;
    assert_eq!(before.counter_progress[kind.index()][0], threshold);
    assert_eq!(before.counter_stages[kind.index()], 1);
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=2 WHERE world_id=encode($1,'hex')::uuid")
        .bind(world_bytes).execute(&harness.pool).await?;
    let after = harness.root.world_changes(world, 2).await?.ok_or("bridge projection")?;
    assert_eq!(after.counter_stages[kind.index()], 2);
    assert_eq!(after.counter_generations[kind.index()], day.counter_generations[kind.index()] + 1);
    assert_eq!(submit(event(threshold + 1, 0)).await?, CreditOutcome::Refused);
    Ok(())
}
