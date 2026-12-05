//! Slice B (#3760) 3d: a pre-issue spell-lane wait is bounded by the holder deadline the podium
//! walk sets around its STEP. With the lane held by another owner, the permit checkout must
//! return `Busy` at that limit instead of waiting for the lane.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};

#[test]
fn spell_lane_permit_returns_busy_at_holder_deadline_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(false).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "holder park podium bound fixture panicked")??;
    Ok(())
}

#[test]
fn house_step_prepublication_runtime_wait_stops_after_lane_acquisition() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("house-step-cutoff", || scenario(true))
}

fn scenario(block_runtime: bool) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "holder_park_podium_bound", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;

        if block_runtime {
            use crate::gameplay_transport::house_transfer::HOUSE_STEP_PREPARED_LANE;
            use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
            use std::{sync::Arc, time::Duration};
            use tokio::{sync::Notify, time::Instant};

            let barrier = Arc::new((Notify::new(), Notify::new()));
            let cutoff = Instant::now() + Duration::from_secs(1);
            let prepare = owner.house_paced_step(deps.actor, deps.admitted.game_session_id, StepDirection::East);
            let mut movement = Box::pin(HOUSE_STEP_PREPARED_LANE.scope(
                Arc::clone(&barrier),
                crate::durability::with_holder_deadline(cutoff, prepare),
            ));
            tokio::select! {
                result = &mut movement => return Err(format!("STEP finished before acquiring its spell lane: {result:?}").into()),
                () = barrier.0.notified() => {}
            }
            let runtime = deps.runtime.lock().await;
            barrier.1.notify_one();
            let (outcome, _) = tokio::time::timeout_at(cutoff + Duration::from_millis(250), movement)
                .await.map_err(|_| "STEP exceeded its prepublication deadline while waiting for the runtime")?;
            assert_eq!(outcome.disposition, StepDisposition::Rejected);
            drop(runtime);
            assert!(owner.spell_lane.try_acquire().is_some(), "the expired STEP must release the lane");
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        // Another owner holds the spell lane for longer than the podium limit.
        let lane = owner.spell_lane.try_acquire().ok_or("spell lane")?;
        let limit = std::time::Duration::from_millis(300);
        let margin = std::time::Duration::from_millis(250);
        let started = tokio::time::Instant::now();
        let bounded = tokio::time::timeout(
            limit + margin,
            crate::durability::with_holder_deadline(started + limit, owner.try_spell_lane_permit()),
        )
        .await
        .map_err(|_| "spell-lane permit outlived its holder deadline")?;
        let waited = started.elapsed();
        assert!(
            matches!(
                bounded.checkout_outcome(),
                crate::gameplay_transport::CheckoutOutcome::Busy(_)
            ),
            "a held spell lane must refuse Busy at the holder deadline"
        );
        assert!(waited >= limit, "Busy before the holder deadline: {waited:?}");
        assert!(waited < limit + margin, "Busy past the holder deadline: {waited:?}");
        println!("holder_park_podium_bound: Busy after {waited:?} (limit {limit:?})");

        drop(lane);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
