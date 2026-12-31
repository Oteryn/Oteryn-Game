//! Running-node planned reset composition. A failed probe cannot authorize a drain.
use super::*;
use crate::durability::world_reset::BundleHouseCatalogue;
use crate::gameplay_transport::gameplay_drain::GameplayDrain;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct ResetWatch {
    requested: AtomicBool,
}

impl ResetWatch {
    /// Whether a Channel of this node has seen the World reset and drains for it.
    pub(super) fn requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }
}

pub(super) async fn serve_watching_reset(
    listener: &tokio::net::TcpListener,
    config: GameplayListenerConfig,
    owners: GameplaySeamOwners<'_, '_, '_>,
    shutdown: &CancellationToken,
    state: &ResetWatch,
    drain: &GameplayDrain,
) -> Result<(), crate::gameplay_transport::GameplayServeError> {
    let root = owners.root;
    let world = owners.world_id;
    let watch = async {
        loop {
            if observe_reset(root, world, state, drain).await {
                std::future::pending::<()>().await;
            }
            if first(
                tokio::time::sleep(Duration::from_secs(5)),
                shutdown.cancelled(),
            )
            .await
            .is_none()
            {
                std::future::pending::<()>().await;
            }
        }
    };
    let serving =
        crate::gameplay_transport::serve_gameplay(listener, config, owners, shutdown, Some(drain));
    match first(serving, watch).await {
        Some(result) => result,
        None => unreachable!("reset watch parks after requesting the sealed drain"),
    }
}

async fn observe_reset(
    root: &DurabilityRoot,
    world: WorldId,
    state: &ResetWatch,
    drain: &GameplayDrain,
) -> bool {
    let reset = DurabilityRoot::with_holder_owner(async {
        // Older loss retries can use a full recovery window before this
        // probe gets the holder. Leave a separate window for its own read.
        let deadline =
            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW.saturating_mul(2);
        crate::durability::with_holder_deadline(deadline, async {
            let mut waiter = None;
            loop {
                match root.retiring_world_reset(world).await {
                    Ok(reset) => return reset,
                    Err(error) if root_busy(&error) => {}
                    Err(_) => return None,
                }
                // Take a FIFO turn behind older operations. Polling only on
                // the watch cadence lets consecutive loss retries overtake us.
                if waiter.is_none() {
                    waiter = root.holder_waiter_by(deadline);
                }
                let now = tokio::time::Instant::now();
                // When the FIFO is full, try to register again as it drains.
                let next = if waiter.is_some() {
                    deadline
                } else {
                    (now + HOLDER_RETRY_FLOOR).min(deadline)
                };
                if now >= deadline || !root.wait_holder_turn(now, next).await {
                    return None;
                }
            }
        })
        .await
    })
    .await;
    if let Some(reset) = reset {
        state.requested.store(true, Ordering::Release);
        drain.request(reset);
        return true;
    }
    false
}

pub(super) fn classify_exit(
    state: &ResetWatch,
    error: Option<crate::gameplay_transport::GameplayServeError>,
) -> Result<(), BootError> {
    if state.requested() {
        return Err(BootError::Readiness("World reset drain"));
    }
    if let Some(error) = error {
        return Err(BootError::GameplayServe(error));
    }
    Ok(())
}

/// The reset and the Channel read these documents through lookups that admit nothing from an
/// invalid one, so the boot refuses it before the first of them runs.
pub(super) fn check_schedules() -> Result<(), boot_report::Refusal> {
    use boot_report::Refusal;
    oteryn_gameplay_foundation::scheduled_events::check()
        .map_err(|error| Refusal::content("event schedule", format_args!("{error:?}")))?;
    oteryn_gameplay_world_change::owner::timed_hatch::check()
        .map_err(|error| Refusal::content("timed world changes", error))
}

pub(crate) async fn recover_retiring(
    root: &DurabilityRoot,
    config: &NodeConfig,
    world: WorldId,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    bundle: Option<&crate::map::boot::CheckedBundle>,
) -> Result<u64, BootError> {
    let retiring = with_retries(
        root,
        (Step::ResetRecord, BootErrorKind::ReadinessFailed),
        config.boot_pass_deadline(),
        boot_step_retryable,
        root_busy,
        || root.retiring_world_reset(world),
    )
    .await
    .map_err(|_| BootError::Readiness("World reset record"))?;
    // The boot check ran before registration; a reset can have been published since.
    world_cutover::check_epoch(root, config, world, bundle).await?;
    if let Some(reset) = retiring {
        let bundle_houses = match (config.world_bundle.is_some(), bundle) {
            (true, Some(checked)) => {
                let (bytes, digest) = checked.encoded_bundle();
                Some(
                    BundleHouseCatalogue::decode(bytes, digest)
                        .map_err(|_| BootError::Readiness("World reset House qualification"))?,
                )
            }
            (false, None) => None,
            _ => return Err(BootError::Readiness("World reset House qualification")),
        };
        let target = qualify_room(world, world_cutover::native_manifest(true).as_deref())?;
        // The epoch row is the replaced content of a bundle World.
        let source = match bundle_houses {
            Some(_) => None,
            None => Some(qualify_room(
                world,
                world_cutover::native_manifest(false).as_deref(),
            )?),
        };
        // Activation rechecks every held House of the World.
        let _boot = root.boot_pass_deadline(config.boot_pass_deadline());
        let started = std::time::Instant::now();
        let wait_until =
            tokio::time::Instant::now() + Duration::from_millis(config.scope.assignment_wait_ms);
        loop {
            let finished = match (&bundle_houses, &source) {
                (Some(catalogue), _) => {
                    root.finish_bundle_world_reset(authority, node, &reset, &target, catalogue)
                        .await
                }
                (None, Some(source)) => {
                    root.finish_world_reset(authority, node, &reset, source, &target)
                        .await
                }
                (None, None) => return Err(BootError::Readiness("World reset completion")),
            };
            match finished {
                Ok(Some(epoch)) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    eprintln!(
                        "event=world_reset_activated elapsed_ms={elapsed_ms} limit=MAP01-RESET-RETIRE-MS limit_ms=600000 world_reset_alarm={} reset_epoch={epoch}",
                        elapsed_ms > 600_000
                    );
                    return Ok(epoch);
                }
                Ok(None) if tokio::time::Instant::now() < wait_until => {}
                Ok(None) => return Err(BootError::Readiness("World reset drain wait")),
                Err(crate::durability::item_decay_retire::DecayRetireError::Unavailable(error))
                    if (boot_step_retryable(&error)
                        || matches!(
                            error,
                            crate::durability::DurabilityError::CommitTransactionTimeout
                        ))
                        && tokio::time::Instant::now() < wait_until => {}
                Err(_) => return Err(BootError::Readiness("World reset completion")),
            }
            tokio::time::sleep(ASSIGNMENT_POLL).await;
        }
    }
    Ok(root
        .active_world_event_epoch(world)
        .await
        .map_err(|_| BootError::Readiness("World reset active epoch"))?
        .unwrap_or(0))
}

pub(super) fn qualify_room(
    world: WorldId,
    manifest: Option<&std::ffi::OsStr>,
) -> Result<crate::content::QualifiedNativeEntryRoom, BootError> {
    match manifest {
        Some(path) => {
            crate::content::qualify_native_entry_room_from_gameplay_manifest(world, Path::new(path))
        }
        None => crate::content::qualify_native_entry_room(world),
    }
    .map_err(|_| BootError::Readiness("World reset content qualification"))
}

#[cfg(test)]
mod fifo_tests {
    use super::*;
    use crate::bestiary_postgres_harness::{
        Harness, TestResult, configured_admin, debug, runtime, scope,
    };
    use crate::durability::world_reset::test_support::seed_retiring;
    use std::{future::poll_fn, task::Poll};

    #[test]
    fn reset_watch_takes_its_turn_between_older_and_newer_holder_waiters() -> TestResult {
        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                runtime()
                    .map_err(debug)?
                    .block_on(async {
                        let h = Harness::create(admin, "reset_watch_fifo", true).await?;
                        let result = watch_fifo(&h).await;
                        h.cleanup().await?;
                        result
                    })
                    .map_err(debug)
            })?
            .join()
            .map_err(|_| "reset watch FIFO thread failed")?
            .map_err(Into::into)
    }

    async fn watch_fifo(h: &Harness) -> TestResult {
        let world = scope()?.world_id();
        seed_retiring(&h.pool, world).await?;
        let root = &h.root;
        root.await_ready().await?;
        let holder = (match root.checkout_ready().checkout_outcome() {
            oteryn_gameplay_durability::durability::CheckoutOutcome::Acquired(value) => Ok(value),
            oteryn_gameplay_durability::durability::CheckoutOutcome::Busy(busy) => {
                Err(oteryn_gameplay_durability::durability::DurabilityError::HolderBusy(busy))
            }
            oteryn_gameplay_durability::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
        let old_turn = CancellationToken::new();
        let mut older = std::pin::pin!(DurabilityRoot::with_holder_owner(async {
            let _ticket = root.holder_waiter().ok_or("older FIFO ticket")?;
            old_turn.cancelled().await;
            drop(
                (match root.checkout_ready().checkout_outcome() {
                    oteryn_gameplay_durability::durability::CheckoutOutcome::Acquired(value) => {
                        Ok(value)
                    }
                    oteryn_gameplay_durability::durability::CheckoutOutcome::Busy(busy) => Err(
                        oteryn_gameplay_durability::durability::DurabilityError::HolderBusy(busy),
                    ),
                    oteryn_gameplay_durability::durability::CheckoutOutcome::Failed(error) => {
                        Err(error)
                    }
                })?,
            );
            Ok::<_, Box<dyn std::error::Error>>(())
        }));
        assert!(
            poll_fn(|cx| Poll::Ready(older.as_mut().poll(cx)))
                .await
                .is_pending()
        );

        let state = ResetWatch::default();
        let drain = GameplayDrain::at_reset_epoch(0);
        let mut watch = std::pin::pin!(observe_reset(root, world, &state, &drain));
        eprintln!("WORLD-RESET-PG: polling the reset watch with a busy holder");
        if poll_fn(|cx| Poll::Ready(watch.as_mut().poll(cx)))
            .await
            .is_ready()
        {
            return Err("reset watch abandoned its probe while the holder was occupied".into());
        }
        assert!(!state.requested.load(Ordering::Acquire));

        let mut newer = std::pin::pin!(DurabilityRoot::with_holder_owner(async {
            let _ticket = root.holder_waiter().ok_or("newer FIFO ticket")?;
            // Retain the newer ticket until the watch gets its turn.
            std::future::pending::<()>().await;
            Ok::<_, Box<dyn std::error::Error>>(())
        }));
        assert!(
            poll_fn(|cx| Poll::Ready(newer.as_mut().poll(cx)))
                .await
                .is_pending()
        );

        drop(holder);
        root.await_ready().await?;
        assert!(
            poll_fn(|cx| Poll::Ready(watch.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        assert!(!state.requested.load(Ordering::Acquire));
        old_turn.cancel();
        older.await?;
        assert!(tokio::time::timeout(Duration::from_secs(2), watch).await?);
        assert!(state.requested.load(Ordering::Acquire));
        Ok(())
    }
}

#[cfg(test)]
#[path = "world_reset_tests.rs"]
mod tests;
