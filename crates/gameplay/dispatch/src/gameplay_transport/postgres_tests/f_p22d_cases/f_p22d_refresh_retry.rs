use super::bosstiary_fixtures::{death, settle};
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::WorldId;
use oteryn_protocol_oteryn::cyclopedia_tracker::{
    COMMAND_TYPE_BOSSTIARY_TRACKER, TrackerAction, TrackerRequest, TrackerSnapshot,
};

#[test]
fn tracker_read_failure_retries_once_with_current_kill_count() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "p22d_refresh_retry", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) = production_generation_with_pin(world, "content-1")?;
        let room = pin.qualified_room().clone();
        let (pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation.active().ok_or("active generation")?);
        let mut admitted = deps.admitted;
        let fence = current_fence(&owner, admitted.game_session_id).await?;
        admitted.item_fence = Some(fence.item_fence());
        let boss = owner
            .reward_table()
            .boss("oteryn:creature.ferumbras")
            .ok_or("Ferumbras reward row")?;
        for expected_count in 1..=2 {
            let facts = {
                let mut runtime = deps.runtime.lock().await;
                death(&mut runtime, fence)?
            };
            settle(&owner, facts, boss).await?;
            if expected_count == 1 {
                assert!(
                    owner
                        .refresh_cyclopedia_tracker(admitted, true)
                        .await
                        .is_empty()
                );
                let tracked = owner
                    .execute_cyclopedia_tracker(
                        admitted,
                        COMMAND_TYPE_BOSSTIARY_TRACKER,
                        TrackerRequest::Change {
                            action: TrackerAction::Add,
                            creature_key: boss.key.clone(),
                        },
                    )
                    .await?
                    .ok_or("add credited boss")?;
                assert_boss_count(&[tracked], &boss.key, 1);
            }
        }

        sqlx::query(
            "ALTER TABLE game_character_cyclopedia_tracker RENAME TO p22d_tracker_unavailable",
        )
        .execute(&h.pool)
        .await?;
        let failed_refresh = owner.refresh_cyclopedia_tracker(admitted, true).await;
        sqlx::query(
            "ALTER TABLE p22d_tracker_unavailable RENAME TO game_character_cyclopedia_tracker",
        )
        .execute(&h.pool)
        .await?;
        assert!(failed_refresh.is_empty());
        assert_boss_count(
            &owner.refresh_cyclopedia_tracker(admitted, true).await,
            &boss.key,
            2,
        );
        assert!(
            owner
                .refresh_cyclopedia_tracker(admitted, true)
                .await
                .is_empty()
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED tracker_read_failure_retries_once_with_current_kill_count"
        );
        Ok(())
    })
}

fn assert_boss_count(updates: &[TrackerSnapshot], key: &str, count: u32) {
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert!(updates[0].boss);
    assert_eq!(updates[0].entries.len(), 1);
    assert_eq!(updates[0].entries[0].creature_key, key);
    assert_eq!(updates[0].entries[0].kill_count, count);
}
