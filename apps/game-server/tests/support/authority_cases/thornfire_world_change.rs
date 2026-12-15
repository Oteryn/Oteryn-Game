//! The World owner commits the phase at reset and keeps native home credit idempotent.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::changes::counters::{CounterKind, Credit, CreditEvent, CreditOutcome};
use crate::foundation::{CharacterId, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use oteryn_gameplay_world_change::phase;

#[test]
fn thornfire_world_save_consumes_distinct_home_credit_once() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(|e| e.to_string())?
                .block_on(scenario(admin)).map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "Thornfire World phase thread failed")??;
    Ok(())
}

async fn scenario(admin: String) -> fixture::TestResult {
    let h = fixture::Harness::create(admin, "thornfire_world", false).await?;
    let result = run(&h).await;
    h.cleanup().await?;
    result
}

async fn run(h: &fixture::Harness) -> fixture::TestResult {
    let scope = fixture::scope()?;
    let RuntimeScopeRefV1::Channel { world_id, channel_id } = scope else {
        return Err("expected Channel fixture".into());
    };
    for epoch in 1..=3_i64 {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')")
            .bind(world_id.as_bytes().as_slice()).bind(epoch).bind([1_u8;32].as_slice()).execute(&h.pool).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world_id.as_bytes().as_slice()).execute(&h.pool).await?;
    let day = h.root.world_changes(world_id, 1).await?.ok_or("restored day")?;
    assert_eq!(day.thornfire_stage, phase::RESTORED);

    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(fixture::debug)?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let character = CharacterId::decode(&fixture::id(fixture::CHARACTER)).map_err(fixture::debug)?;
    let membership = phase::membership().ok_or("authored Shadowthorn membership")?;
    let event = |home: u8| {
        let mut occurrence = world_id.as_bytes().to_vec();
        occurrence.extend_from_slice(channel_id.as_bytes());
        occurrence.extend_from_slice(&generation.get().to_be_bytes());
        occurrence.extend_from_slice(&u32::from(home).to_be_bytes());
        occurrence.extend_from_slice(&1_u64.to_be_bytes());
        CreditEvent {
            source_kind: 1, occurrence, credits: vec![(CounterKind::Thornfire, Credit::Kill(home))],
            counter_generations: day.counter_generations, occurred_at_ms: 100, character: Some(character),
        }
    };
    for (pos, creature, _) in membership.homes(phase::RESTORED) {
        let home = membership.home_ordinal(*pos, creature).ok_or("original home")?;
        assert!(matches!(h.root.credit_world_change_event(
            &authority, &h.node, scope, generation, 1, event(home)
        ).await?, CreditOutcome::Applied { .. }));
    }
    assert_eq!(h.root.credit_world_change_event(
        &authority, &h.node, scope, generation, 1, event(0)
    ).await?, CreditOutcome::AlreadyApplied);
    assert_eq!(h.root.world_changes(world_id, 1).await?.ok_or("unchanged day")?.thornfire_stage, phase::RESTORED);

    for epoch in 2..=3_i64 {
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2 WHERE world_id=encode($1,'hex')::uuid")
            .bind(world_id.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
        assert_eq!(h.root.world_changes(world_id, u64::try_from(epoch)?).await?.ok_or("burning decision")?.thornfire_stage, phase::BURNING);
    }
    assert_eq!(h.root.credit_world_change_event(
        &authority, &h.node, scope, generation, 1, event(0)
    ).await?, CreditOutcome::Refused);
    Ok(())
}
