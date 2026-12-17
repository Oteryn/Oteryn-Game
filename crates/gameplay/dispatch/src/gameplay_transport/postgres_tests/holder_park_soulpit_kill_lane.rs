//! #3760 r1 T1: a Task Board or EXTRA equipment command settles earlier deaths first
//! (`task_board_lane_after_kills`). A refused holder checkout on the Animus read of a pending
//! Soulpit kill parks that command as `Busy`; it is neither a deferral nor a rejection, and
//! the kill stays queued for the parked retry.
use super::fixture::{Harness, debug, run};
use super::pending_soulpit_kill_fixtures::queue_soulpit_boss_kill;
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session};
use crate::durability::CheckoutOutcome;

use crate::gameplay_transport::kill_reward::SOULPIT_ANIMUS_CHECKOUT;
use std::sync::Arc;
use tokio::sync::Notify;

#[test]
fn refused_soulpit_animus_checkout_parks_the_task_board_lane_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("holder-park-soulpit-kill", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(
                admin,
                "holder_park_soulpit_kill",
                false,
                false,
            )
            .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let session = deps.admitted.game_session_id;
            let (controller, _) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let active = controller.active().ok_or("active generation")?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            let mut admitted = deps.admitted;
            // The settlement reads Animus only for a progression-bound principal.
            Box::pin(owner.admit_progression_session(&mut admitted)).await;
            owner
                .progression_binding(session)
                .ok_or("progression binding")?;
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|_| "fence read")?
                .ok_or("current fence")?;
            queue_soulpit_boss_kill(&owner, &fence, deps.actor).await?;
            maintain_ready(&h.root).await?;

            let (lane, refusal) = {
                let barrier = Arc::new((Notify::new(), Notify::new()));
                let mut drive = std::pin::pin!(
                    SOULPIT_ANIMUS_CHECKOUT
                        .scope(Arc::clone(&barrier), owner.task_board_lane_after_kills(),)
                );
                tokio::select! {
                    () = barrier.0.notified() => {}
                    _ = &mut drive => return Err("Soulpit lane ended before the Animus checkout".into()),
                }
                let held = h.root.issue_ready_semantic_pass().await?;
                barrier.1.notify_one();
                let (lane, refusal) = crate::durability::observe_checkout_refusal(drive).await;
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                (lane, refusal)
            };
            let parked = matches!(lane, CheckoutOutcome::Busy(_));
            let failed = matches!(lane, CheckoutOutcome::Failed(_));
            drop(lane);
            let queued = owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            assert!(
                refusal.is_some(),
                "the Animus checkout must meet the held pass"
            );
            assert!(
                !failed,
                "a refused Animus checkout must not defer or refuse the command"
            );
            assert!(
                parked,
                "a refused Animus checkout parks the command as Busy"
            );
            assert!(queued, "the Soulpit kill stays queued for the parked retry");
            Ok(())
        })
    })
}
