use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, SAVES, TestResult, fence, prepare_current_session, reset, track};
use crate::durability::{DurabilityRoot, fresh_admission::FreshAdmissionStore};
use crate::foundation::{ChannelRuntimeV1, GameSessionState};
use crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, LogoutReply};
use oteryn_protocol_oteryn::logout::LogoutResult;
use std::future::{Future, poll_fn};
use std::task::Poll;
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

#[test]
fn logout_release_retries_busy_holder_within_bound() -> TestResult {
    release_with_busy_holder(false)
}

#[test]
fn logout_release_exhausted_only_after_bound() -> TestResult {
    release_with_busy_holder(true)
}

fn release_with_busy_holder(exhaust: bool) -> TestResult {
    run_async(async move |admin| {
        reset();
        let harness =
            Harness::create_with_admission_seed(admin, "logout_release_retry", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&harness, &authority);
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        deps.bind_current_lease(&owner).await?;
        track(&owner, &deps)?;

        // The actor has no Monk state. Waiting on its revision slot stops the real
        // release after its monk fence read and before its next DB read (conditions).
        let character = fence(1)?.character_id;
        let started = Instant::now();
        let watchdog = started + Duration::from_secs(10);
        // Keep the injected checkout in the same holder queue owner as the
        // command, so its existing retry ticket cannot exclude the fixture.
        let (reply, refused) = DurabilityRoot::with_holder_owner(async {
            let logout = owner.logout_command(deps.admitted, 4);
            // A 1.5 MiB logout future overflowed the 64 MiB node stack in the serve path.
            let bytes = std::mem::size_of_val(&logout);
            assert!(bytes < 64 * 1024, "logout future is {bytes} bytes");
            let mut logout = Box::pin(logout);
            let mut refused = 0;
            let reply = loop {
                let slot = owner.revision_sequencer.acquire(character).await;
                let next = timeout_at(
                    watchdog,
                    poll_fn(|cx| {
                        if let Poll::Ready(reply) = logout.as_mut().poll(cx) {
                            return Poll::Ready(Ok(Ok(reply)));
                        }
                        if SAVES.get() > refused && harness.root.is_ready() {
                            return Poll::Ready(crate::gameplay_transport::fixture_checkout(harness.root.checkout_semantic_pass()).map(Err));
                        }
                        Poll::Pending
                    }),
                )
                .await??;
                let held = match next {
                    Ok(reply) => break reply,
                    Err(held) => held,
                };
                assert!(!owner.states.fence_holders.counts().is_empty());
                drop(slot);
                // With the only holder checked out, conditions cannot read. Settlement
                // waits on the holder too, so the first poll cannot complete the command.
                assert!(
                    poll_fn(|cx| Poll::Ready(logout.as_mut().poll(cx)))
                        .await
                        .is_pending()
                );
                assert!(deps.runtime.try_lock().is_ok());
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                refused += 1;
                if !exhaust {
                    break timeout_at(watchdog, logout.as_mut()).await?;
                }
            };
            Ok::<_, Box<dyn std::error::Error>>((reply, refused))
        })
        .await?;
        let elapsed = started.elapsed();
        eprintln!(
            "logout release reply={reply:?} refused={refused} elapsed_ms={}",
            elapsed.as_millis()
        );

        let store = FreshAdmissionStore::from_root(harness.root.clone());
        if exhaust {
            assert_eq!(reply, LogoutReply::Result(LogoutResult::Busy));
            assert!(
                elapsed >= COMMAND_HOLDER_WINDOW,
                "release returned Busy before the bound: {elapsed:?}"
            );
            assert!(
                refused >= 2,
                "release must retry after the first refused checkout"
            );
            assert_eq!(
                store.current_session(session).await?.session_state(),
                GameSessionState::Active
            );
            {
                let mut runtime = deps.runtime.lock().await;
                let token = ChannelRuntimeV1::transition_fence(
                    runtime.mint_transition_fence().map_err(debug)?,
                );
                runtime
                    .fence_player_writes(actor, session, token)
                    .map_err(debug)?;
                assert!(
                    runtime
                        .lift_player_fence(actor, session, token)
                        .map_err(debug)?
                );
            }
            assert_eq!(
                owner.logout_command(deps.admitted, 5).await,
                LogoutReply::Result(LogoutResult::Accepted)
            );
        } else {
            assert_eq!(refused, 1);
            assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
            assert!(
                SAVES.get() >= 2,
                "the same logout command must retry the release"
            );
        }
        assert_eq!(
            store.current_session(session).await?.session_state(),
            GameSessionState::Terminal
        );
        assert!(
            deps.runtime
                .lock()
                .await
                .player_control_facts(actor, session)
                .is_err()
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
