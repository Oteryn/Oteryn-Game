use super::planned_world_reset_fixtures::reset_fixture;
use super::*;
use crate::durability::{DurabilityRoot, ROOT_RECOVERY_WINDOW};
use crate::foundation::GameSessionState;
use crate::gameplay_transport::HOLDER_TICKET_REGISTERED;
use crate::gameplay_transport::listener::{LostControl, control_loss_lifecycle};
use std::sync::Arc;

#[test]
fn planned_world_reset_does_not_renew_a_busy_control_loss() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "busy planned World reset thread failed")?
        .map_err(Into::into)
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let harness =
            Harness::create_with_admission_seed(admin, "planned_reset_busy_loss", true, false)
                .await?;
        let result = busy_loss(&harness).await;
        harness.cleanup().await?;
        result
    })
}

async fn busy_loss(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let dependencies = Dependencies::new()?;
    let owner = dependencies.owner(harness, &authority);
    dependencies.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(dependencies.actor)
        .map_err(debug)?;
    track(&owner, &dependencies)?;
    reset_fixture::seed_retiring(&harness.pool, owner.world_id).await?;
    let retiring = harness
        .root
        .retiring_world_reset(owner.world_id)
        .await?
        .ok_or("sealed retiring reset")?;

    let holder = crate::gameplay_transport::fixture_checkout(harness.root.checkout_ready())?;
    let queued = Arc::new(tokio::sync::Notify::new());
    let shutdown = oteryn_foundation::CancellationToken::new();
    let mut lifecycle = Box::pin(DurabilityRoot::with_holder_owner(
        HOLDER_TICKET_REGISTERED.scope(
            Arc::clone(&queued),
            control_loss_lifecycle(
                &owner,
                LostControl {
                    pending_join: None,
                    session: dependencies.admitted,
                    wait: Duration::ZERO,
                    reset: Some(retiring),
                },
                &shutdown,
            ),
        ),
    ));
    tokio::time::timeout(ROOT_RECOVERY_WINDOW, async {
        tokio::select! {
            () = &mut lifecycle => Err("control loss ended without entering the holder FIFO"),
            () = queued.notified() => Ok(()),
        }
    })
    .await??;
    eprintln!("WORLD-RESET-PG: planned loss queued for the occupied holder");
    tokio::time::timeout(
        ROOT_RECOVERY_WINDOW + Duration::from_secs(2),
        &mut lifecycle,
    )
    .await
    .map_err(|_| "planned reset kept retrying control loss after its recovery window")?;
    assert!(!shutdown.is_cancelled());
    drop(holder);
    harness.root.await_ready().await?;

    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let session = dependencies.admitted.game_session_id;
    let current = store.current_session(session).await?;
    assert_eq!(current.session_state(), GameSessionState::Active);
    assert!(current.current_control_loss_epoch().is_none());
    assert_eq!(
        current.current_transport(),
        dependencies
            .admitted
            .controller
            .map(|controller| controller.transport)
    );
    assert!(
        !harness
            .root
            .retire_world_reset_ground(&authority, &harness.node, &retiring)
            .await
            .map_err(debug)?
    );
    let successor = fixture::registered_node(&harness.root, 2).await?;
    reset_fixture::replace(harness, owner.world_id, owner.channel_id, &successor).await?;
    harness
        .root
        .revoke_node_registration(harness.node.fact())
        .await
        .map_err(debug)?;
    assert!(
        harness
            .root
            .retire_world_reset_ground(&authority, &successor, &retiring)
            .await
            .map_err(debug)?
    );
    assert_eq!(
        store.current_session(session).await?.session_state(),
        GameSessionState::Terminal
    );
    Ok(())
}
