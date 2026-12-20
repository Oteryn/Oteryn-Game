//! Grace expiry polls staff decisions before every release attempt. A busy holder at that
//! poll must be waited for, not end the attempt: under steady holder use a one-shot poll
//! lost every time and the lost session was never released (node boot world=1).
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::connection::{
    ControlLossResult, FreshAdmissionAuthority, GraceExpiryResult,
};

#[test]
fn unpublished_join_loss_survives_a_busy_recovery_window() -> TestResult {
    use crate::gameplay_transport::connection::join_recovery::{JoinAction, UnpublishedJoin};
    use crate::gameplay_transport::connection::{AdmittedSession, AdmissionRefusal, FreshAdmissionAttempt};
    use crate::gameplay_transport::listener::{LostControl, control_loss_lifecycle};
    use oteryn_foundation::CancellationToken;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    struct Authority {
        first_attempt: AtomicBool,
        loss_recorded: AtomicBool,
    }

    impl FreshAdmissionAuthority for Authority {
        async fn admit(&self, _: FreshAdmissionAttempt<'_>) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Unavailable)
        }

        async fn settle_unpublished_join(
            &self,
            _: &mut UnpublishedJoin,
            ended: AdmittedSession,
        ) -> Result<AdmittedSession, ()> {
            if self.first_attempt.swap(false, Ordering::Relaxed) {
                let deadline = crate::durability::holder_deadline().ok_or(())?;
                tokio::time::sleep_until(deadline).await;
                return Err(());
            }
            Ok(ended)
        }

        async fn lose_control(
            &self,
            _: AdmittedSession,
            _: Duration,
            _: Option<&crate::durability::world_reset::RetiringWorldReset>,
        ) -> ControlLossResult {
            self.loss_recorded.store(true, Ordering::Relaxed);
            ControlLossResult::Recorded
        }

        async fn expire_control_loss(&self, _: AdmittedSession) -> GraceExpiryResult {
            GraceExpiryResult::Released
        }
    }

    let session = Dependencies::new()?.admitted;
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?
        .block_on(async {
            let authority = Authority {
                first_attempt: AtomicBool::new(true),
                loss_recorded: AtomicBool::new(false),
            };
            let lost = LostControl {
                pending_join: Some(Box::new(UnpublishedJoin {
                    source: session,
                    action: JoinAction::NativeActivity,
                    house: None,
                    committed: true,
                })),
                session,
                wait: Duration::ZERO,
                reset: None,
            };
            tokio::time::timeout(
                crate::durability::ROOT_RECOVERY_WINDOW * 2,
                control_loss_lifecycle(&authority, lost, &CancellationToken::new()),
            ).await?;
            assert!(authority.loss_recorded.load(Ordering::Relaxed),
                "a briefly unavailable reconciliation must not strand the active session");
            Ok(())
        })
}

#[test]
fn staff_release_poll_waits_for_busy_holder_on_lost_session_postgres() -> TestResult {
    run_scenario(std::time::Duration::from_millis(150))
}

#[test]
fn staff_release_poll_waits_through_lifecycle_holder_contention_postgres() -> TestResult {
    run_scenario(std::time::Duration::from_millis(1_500))
}

fn run_scenario(hold_duration: std::time::Duration) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(hold_duration).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "staff release holder fixture panicked")??;
    Ok(())
}

fn scenario(hold_duration: std::time::Duration) -> TestResult {
    run(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "staff_release_holder_busy", true, false)
                .await?;
        prepare_current_session(&h).await?;
        h.seed_pvp_target().await?;
        crate::gameplay_transport::monk_save::postgres_tests::appearance_change_postgres_fixtures::observer_visibility_tests::admit(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        super::track(&owner, &deps)?;
        owner
            .states
            .command_ingress
            .admit(deps.admitted.game_session_id);
        assert_eq!(
            owner
                .lose_control(deps.admitted, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
        // Another owner's pass holds the single holder when the poll starts and
        // returns it within the lifecycle holder window.
        let holder = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass()).map_err(debug)?;
        let (polled, ()) = tokio::join!(owner.release_staff_session(deps.admitted), async {
            tokio::time::sleep(hold_duration).await;
            drop(holder);
        });
        assert_eq!(
            polled,
            GraceExpiryResult::NotApplicable,
            "a busy holder at the staff poll is waited for, not an unknown release"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
