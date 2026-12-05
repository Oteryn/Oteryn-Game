//! #3760 r1 T1: a Task Board or EXTRA equipment command settles earlier deaths first
//! (`task_board_lane_after_kills`). A refused holder checkout on the Animus read of a pending
//! Soulpit kill parks that command as `Busy`; it is neither a deferral nor a rejection, and
//! the kill stays queued for the parked retry.
use super::fixture::{Harness, debug, run};
use super::pending_soulpit_kill_fixtures::queue_soulpit_boss_kill;
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session};
use crate::durability::CheckoutOutcome;

const ANIMUS_SITE: &str = "durability/animus_mastery.rs";

// RED (by trace) on 161607925: `kill_reward.rs:3851-3855` mapped every Animus read error of
// `settle_soulpit` to `SettleVerdict::Retry`; the drain deferred (`settlement_retry`) and
// `task_board_lane_after_kills` returned `Failed(Unavailable)`, which refuses the command.
#[test]
fn refused_soulpit_animus_checkout_parks_the_task_board_lane_postgres() -> TestResult {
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
                .map_err(|()| "fence read")?
                .ok_or("current fence")?;
            queue_soulpit_boss_kill(&owner, &fence, deps.actor).await?;
            maintain_ready(&h.root).await?;

            crate::durability::force_checkout_refusals(ANIMUS_SITE, 1);
            let lane = owner.task_board_lane_after_kills().await;
            let left = crate::durability::forced_checkout_refusals_left(ANIMUS_SITE);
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
            assert_eq!(
                left, 0,
                "the Soulpit settlement's Animus read met the refusal"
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
