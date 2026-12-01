//! The callback's camp requirement resolves against the persisted current server save.
use super::{TestResult, fixture};
use crate::durability::world_event::changes;
use oteryn_gameplay_world_change::variants::NomadCamp;

#[test]
fn nomads_cache_gates_follow_the_committed_camp_across_resets() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("nomads-camp-reset", || {
        fixture::run(async |admin| {
            let h = fixture::Harness::create(admin, "nomads_camp_reset", false).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &fixture::Harness) -> TestResult {
    let world = crate::foundation::WorldId::decode(&fixture::id(42)).map_err(fixture::debug)?;
    let callbacks: Vec<_> = oteryn_gameplay_quests::quest::world_callbacks::load()?
        .into_iter()
        .filter(|row| row.quest == "oteryn:quest.authored.nomads_mini_world_change")
        .filter_map(|row| row.world_change)
        .collect();
    assert!(!callbacks.is_empty());
    let gates: std::collections::BTreeSet<_> = callbacks.iter().collect();
    assert_eq!(gates.len(), callbacks.len() / 2);
    let mut previous = 0;
    for expected in NomadCamp::ALL.map(Some).into_iter().chain([None]) {
        let epoch = (previous + 1..previous + 1000)
            .find(|epoch| changes::roll(world, *epoch, 0).is_ok_and(|day| day.nomads == expected))
            .ok_or("deterministic camp day")?;
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
            .bind(world.as_bytes().as_slice())
            .bind(epoch.to_string())
            .bind([7u8;32].as_slice())
            .execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_world_reset_active(world_id,reset_epoch) VALUES(encode($1,'hex')::uuid,$2::text::numeric) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch")
            .bind(world.as_bytes().as_slice())
            .bind(epoch.to_string())
            .execute(&h.pool).await?;
        // The real day recorder backfills from the committed reset's clock, with no seeded draw.
        let stored = h
            .root
            .world_changes(world, epoch)
            .await?
            .ok_or("persisted camp day")?;
        assert_eq!(stored.nomads, changes::roll(world, epoch, 0)?.nomads);
        for key in &callbacks {
            assert_eq!(
                h.root.world_change_active(world, key).await?,
                expected.is_some_and(|camp| key.strip_prefix("nomads/") == Some(camp.key()))
            );
        }
        if previous != 0 {
            assert!(h.root.world_changes(world, previous).await?.is_none());
        }
        previous = epoch;
    }
    eprintln!("POSTGRES_CASE_COMPLETED nomads_cache_gates_follow_the_committed_camp_across_resets");
    Ok(())
}
