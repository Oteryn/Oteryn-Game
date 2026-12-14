use super::fixture::{Harness, debug, run};
use super::soulpit_shared_entry_fixtures::{admit, prepare_source};
use super::{Dependencies, TestResult};
use crate::monster_owner_cycle::respawn_job::RespawnExit;
use oteryn_foundation::CancellationToken;
use std::time::Duration;

#[test]
fn soulpit_owner_pass_transient_failure_retries_without_retire() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("soulpit-pass-retry", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "soulpit_pass_retry", true, false)
                .await?;
            {
                super::reset();
                let source = prepare_source(&h).await?;
                let deps = Dependencies::new()?;
                let entered = admit(&h, &deps, &source).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let admission = deps.owner(&h, &authority);
                let fence = entered.destination;
                let pass = crate::gameplay_transport::BossActivityHandoff;
                let Err(failure) = pass
                    .drive_soulpit(&admission, admission.owner_now().get(), false)
                    .await
                else {
                    return Err("absent Instance was accepted".into());
                };
                assert_eq!(failure.step, "activity_runtime_get");
                assert!(failure.transient());
                assert_eq!(
                    failure.actual_generation,
                    Some(fence.scope_ownership_generation.get())
                );
                assert_eq!(failure.actual_node, Some(h.node.fact().node_id()));

                let stop = CancellationToken::new();
                let mut cadence = std::pin::pin!(admission.run_soulpits(&stop));
                for _ in 0..2 {
                    tokio::select! {
                        biased;
                        exit = &mut cadence => return Err(format!("owner exited during retry: {exit:?}").into()),
                        returned = tokio::time::timeout(Duration::from_millis(500), h.root.holder_return_notification()) => returned?,
                    }
                }
                stop.cancel();
                assert_eq!(cadence.await, RespawnExit::Shutdown);
                assert!(deps.runtime.lock().await.owner_fence().is_ok());
            }
            h.cleanup().await
        })
    })
}

#[test]
fn soulpit_owner_pass_survives_holder_contention_past_retry_window() -> TestResult {
    contended_cadence(false)
}

#[test]
fn soulpit_owner_pass_rechecks_retry_deadline_after_transition_lock() -> TestResult {
    contended_cadence(true)
}

fn contended_cadence(block_transition: bool) -> TestResult {
    use std::future::{Future, poll_fn};
    use std::task::Poll;

    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("soulpit-pass-contention", move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "soulpit_pass_busy", true, false)
                .await?;
            {
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let deps = Dependencies::new()?;
                let admission = deps.owner(&h, &authority);
                let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
                let stop = CancellationToken::new();
                let mut cadence = std::pin::pin!(admission.run_soulpits(&stop));
                tokio::time::pause();
                async fn poll_cadence(
                    mut cadence: std::pin::Pin<&mut impl Future<Output = RespawnExit>>,
                ) -> Poll<RespawnExit> {
                    poll_fn(|cx| Poll::Ready(cadence.as_mut().poll(cx))).await
                }
                assert_eq!(poll_cadence(cadence.as_mut()).await, Poll::Pending);
                if block_transition {
                    let transition = admission.activity_runtimes.soulpit_transitions.lock().await;
                    tokio::time::advance(Duration::from_millis(20)).await;
                    assert_eq!(poll_cadence(cadence.as_mut()).await, Poll::Pending);
                    // A new pass would read this terminal fence. An expired retry must
                    // reschedule before doing so.
                    deps.runtime.lock().await.retire_owner_cycle();
                    tokio::time::advance(Duration::from_millis(500)).await;
                    drop(transition);
                    assert_eq!(poll_cadence(cadence.as_mut()).await, Poll::Pending);
                    tokio::time::advance(Duration::from_millis(20)).await;
                    assert_eq!(
                        poll_cadence(cadence.as_mut()).await,
                        Poll::Ready(RespawnExit::StaleOwner)
                    );
                } else {
                    tokio::time::advance(Duration::from_millis(600)).await;
                    assert_eq!(poll_cadence(cadence.as_mut()).await, Poll::Pending);
                    assert!(deps.runtime.lock().await.owner_fence().is_ok());
                }
                tokio::time::resume();
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                if !block_transition {
                    tokio::select! {
                        biased;
                        exit = &mut cadence => return Err(format!("owner exited after holder return: {exit:?}").into()),
                        returned = tokio::time::timeout(Duration::from_secs(1), h.root.holder_return_notification()) => returned?,
                    }
                    stop.cancel();
                    assert_eq!(cadence.await, RespawnExit::Shutdown);
                    assert!(deps.runtime.lock().await.owner_fence().is_ok());
                }
            }
            h.cleanup().await
        })
    })
}

#[test]
fn soulpit_owner_pass_terminal_failure_retires_with_cause() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("soulpit-pass-terminal", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "soulpit_pass_terminal", true, false)
                    .await?;
            {
                let deps = Dependencies::new()?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let admission = deps.owner(&h, &authority);
                let binding = {
                    let mut runtime = deps.runtime.lock().await;
                    let binding = runtime.binding();
                    runtime.retire_owner_cycle();
                    binding
                };
                let stop = CancellationToken::new();
                let mut cadence = std::pin::pin!(admission.run_soulpits(&stop));
                let mut exit = std::task::Poll::Pending;
                let lines = std::future::poll_fn(|cx| {
                    let lines = oteryn_error_codes::capture(|| exit = cadence.as_mut().poll(cx));
                    std::task::Poll::Ready(lines)
                })
                .await;
                assert_eq!(exit, std::task::Poll::Ready(RespawnExit::StaleOwner));
                let generation = binding.scope_generation().get();
                let node = sqlx::types::Uuid::from_bytes(*binding.node_id().as_bytes());
                let failure = format!(
                    "event=soulpit_owner_pass_failed step=channel_owner_fence transient=false expected_generation={generation} actual_generation={generation} actual_node={node} error=WrongScope"
                );
                let failure_at = lines
                    .iter()
                    .position(|line| line.contains(&failure))
                    .ok_or_else(|| format!("missing owner pass failure in {lines:?}"))?;
                let exit_at = lines
                    .iter()
                    .position(|line| {
                        line.contains("event=gameplay_respawn_owner_exit owner=soulpits")
                            && line.contains("cause=owner_pass_failed")
                    })
                    .ok_or("missing Soulpit retirement")?;
                assert!(failure_at < exit_at);
                assert!(deps.runtime.lock().await.owner_fence().is_err());
            }
            h.cleanup().await
        })
    })
}
