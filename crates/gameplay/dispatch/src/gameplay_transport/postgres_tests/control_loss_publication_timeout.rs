use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::kill_reward_e2e_fixtures::scenario_thread::{run_async, with_fixture};
use super::*;
use crate::foundation::{AuthenticatedTransportRefV1, ControlLossMark, GameSessionState};
use crate::gameplay_transport::connection::{
    ControlLossResult, FreshAdmissionAuthority, ResumeAttempt,
};
use crate::gameplay_transport::control_loss::{
    CONTROL_LOSS_TEST_GRACE_SECONDS, LOSS_PUBLICATION_BARRIER,
};
use std::sync::Arc;
use tokio::sync::Notify;
use tokio::time::Instant;

#[test]
fn control_loss_publication_retries_after_deadline_then_resumes_postgres() -> TestResult {
    let Ok(_) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    publication_timeout(false)
}

#[test]
fn control_loss_publication_retries_after_deadline_then_expires_postgres() -> TestResult {
    let Ok(_) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    publication_timeout(true)
}

fn publication_timeout(expire: bool) -> TestResult {
    run_async(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "loss_publication_timeout", expire, false)
                .await?;
        with_fixture(h, async |h| {
            let recovery = RecoverySource::start(h).await?;
            prepare_owned_session(h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let deps = Dependencies::new()?;
            let mut owner = deps.owner(h, &authority);
            owner.evidence = &recovery.evidence;
            deps.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            if expire {
                track(&owner, &deps)?;
            }
            let store = FreshAdmissionStore::from_root(h.root.clone());
            let mut admitted = deps.admitted;
            let session = admitted.game_session_id;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(
                store.current_session(session).await?,
            );
            deps.bind_lease(admitted.item_fence.ok_or("initial session fence")?).await?;
            owner.states.command_ingress.admit(session);

            let barrier = Arc::new((Notify::new(), Notify::new()));
            let grace = if expire { 1 } else { crate::gameplay_transport::SAME_SESSION_GRACE_SECONDS };
            let deadline = Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
            let mut loss = Box::pin(crate::gameplay_transport::within_operation(
                deadline,
                CONTROL_LOSS_TEST_GRACE_SECONDS.scope(
                    grace,
                    LOSS_PUBLICATION_BARRIER.scope(
                        barrier.clone(),
                        Box::pin(owner.lose_control(admitted, Duration::ZERO, None)),
                    ),
                ),
            ));
            tokio::select! {
                () = barrier.0.notified() => {}
                result = &mut loss => return Err(format!("loss ended before durable commit: {result:?}").into()),
            }
            {
                // Let publication run while its real runtime lock is held.
                let runtime = owner.runtime.lock().await;
                barrier.1.notify_one();
                assert!(loss.await.is_err(), "listener deadline must elapse while publishing");
                assert_eq!(
                    runtime.player_control_facts(deps.actor, session).map_err(debug)?.control_loss,
                    None,
                );
            }

            let committed = store.current_session(session).await?;
            assert_eq!(committed.session_state(), GameSessionState::Reconnectable);
            assert_eq!(committed.current_transport(), None);
            let epoch = committed.current_control_loss_epoch().ok_or("committed loss epoch")?;
            assert_eq!(epoch.get(), 1);
            let original = store.owning_loss(session, epoch).await?.ok_or("owning loss receipt")?;

            let mut stale = admitted;
            stale.continuity.connection_generation = 0;
            assert_eq!(
                Box::pin(owner.lose_control(stale, Duration::ZERO, None)).await,
                ControlLossResult::NotApplicable,
            );
            assert_eq!(
                owner.runtime.lock().await.player_control_facts(deps.actor, session).map_err(debug)?.control_loss,
                None,
            );
            assert_eq!(
                crate::gameplay_transport::within_operation(
                    Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
                    Box::pin(owner.lose_control(admitted, Duration::ZERO, None)),
                ).await?,
                ControlLossResult::Recorded,
                "retry must publish the committed loss",
            );
            assert_eq!(store.current_session(session).await?, committed);
            assert_eq!(store.owning_loss(session, epoch).await?, Some(original));
            assert_eq!(
                owner.runtime.lock().await.player_control_facts(deps.actor, session).map_err(debug)?.control_loss,
                Some(ControlLossMark {
                    epoch: epoch.get(),
                    grace_deadline: committed.current_original_grace_deadline().ok_or("committed grace deadline")?,
                }),
            );
            assert_eq!(
                owner.states.lost.lock().map_err(debug)?.get(&session).copied(),
                Some(admitted),
            );

            if expire {
                assert_eq!(
                    Box::pin(owner.expire_control_loss(admitted)).await,
                    GraceExpiryResult::Released,
                );
                assert_eq!(store.current_session(session).await?.session_state(), GameSessionState::Terminal);
            } else {
                let token = RecoverySource::token(2)?;
                let transport = AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?;
                let resumed = Box::pin(owner.resume(ResumeAttempt {
                    game_session_id: session,
                    recovery_material: token.as_bytes(),
                    transport,
                    last_applied_server_sequence: admitted.continuity.server_sequence,
                    supported_capabilities: &[],
                })).await.map_err(debug)?;
                assert_eq!(resumed.continuity.connection_generation, 2);
                let active = store.current_session(session).await?;
                assert_eq!(active.session_state(), GameSessionState::Active);
                assert_eq!(active.current_transport(), Some(transport));
                assert_eq!(active.current_connection_generation().get(), 2);
                assert_eq!(
                    Box::pin(owner.lose_control(admitted, Duration::ZERO, None)).await,
                    ControlLossResult::NotApplicable,
                );
                assert_eq!(store.current_session(session).await?, active);
            }
            Ok(())
        }).await
    })
}
