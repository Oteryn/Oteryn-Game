//! The current World owner observes server-save fallback and retires the exact escape.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::creature_cycle::{HORSE_STATION, HORSE_STATION_STABLED, Observation};
use crate::foundation::ScopeOwnershipGeneration;

#[test]
fn horse_station_world_change_survives_poll_replay_and_restores_stables() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else { return Ok(()); };
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        fixture::runtime().map_err(fixture::debug)?.block_on(async {
            let h = fixture::Harness::create(admin, "horse_station_cycle", false).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        }).map_err(fixture::debug)
    })?.join().map_err(|_| "horse station scenario thread failed")??;
    Ok(())
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let scope = fixture::scope()?;
    let world = scope.world_id();
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(fixture::debug)?;
    for epoch in [1_i64, 2] {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,clock_timestamp(),to_char(clock_timestamp() AT TIME ZONE 'Europe/Berlin','YYYY-MM'))")
            .bind(world.as_bytes().as_slice()).bind(epoch).bind([7u8;32].as_slice()).execute(&h.pool).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    let poll = |reset_epoch, qualifying_return| h.root.poll_world_creature_cycle(
        &authority, &h.node, HORSE_STATION, Observation { scope, generation, reset_epoch, qualifying_return },
    );
    let normal = poll(1, None).await?.ok_or("normal herd")?;
    assert_eq!(normal.wave, None);
    assert!(h.root.world_change_active(world, HORSE_STATION_STABLED).await?);
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=2 WHERE world_id=encode($1,'hex')::uuid")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    assert!(poll(1, None).await?.is_none());
    let escaped = poll(2, None).await?.ok_or("escaped herd")?;
    assert_eq!(escaped.wave, Some(0));
    assert!(escaped.cycle_generation > normal.cycle_generation);
    assert!(h.root.world_change_active(world, HORSE_STATION.key).await?);
    assert!(!h.root.world_change_active(world, HORSE_STATION_STABLED).await?);
    let replay = poll(2, Some(normal.cycle_generation)).await?.ok_or("escape replay")?;
    assert_eq!(replay.cycle_generation, escaped.cycle_generation);
    assert_eq!(replay.wave, escaped.wave);
    let restored = poll(2, Some(escaped.cycle_generation)).await?.ok_or("restored herd")?;
    assert_eq!(restored.wave, None);
    assert!(restored.cycle_generation > escaped.cycle_generation);
    let replay = poll(2, Some(escaped.cycle_generation)).await?.ok_or("return replay")?;
    assert_eq!(replay.cycle_generation, restored.cycle_generation);
    assert_eq!(replay.wave, restored.wave);
    assert!(h.root.world_change_active(world, HORSE_STATION_STABLED).await?);
    Ok(())
}
