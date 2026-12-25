//! House transfer ingress waits for transient holder contention on either source scope.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{
    RecoverySource, drive, initialize_transfer_source, prepare_owned_session, prepare_transfer_scene,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FreshAdmissionAuthority, TRANSFER_GUARD_BARRIER, TransferGuard,
};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
use oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1;
use std::{future::Future, sync::Arc, time::Duration};
use tokio::sync::Notify;

#[test]
fn g07_house_transfer_waits_for_busy_ingress_guards_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let rt =
                crate::bestiary_postgres_harness::runtime().map_err(|error| error.to_string())?;
            rt.block_on(async {
                let h =
                    Harness::create_with_admission_seed(admin, "g07_transfer_guard", true, false)
                        .await?;
                let result = check_transfer_guards(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "G07 House guard scenario panicked")??;
    Ok(())
}

async fn check_transfer_guards(h: &Harness) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active native generation")?);
    owner.movement_cells = (&cells).into();
    owner.evidence = &recovery.evidence;
    let mut source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    drop(owner);
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &recovery.evidence;

    let capabilities = [CAPABILITY_HOUSE_TRANSFER_V1, CAPABILITY_BOSS_ENCOUNTER_V1];
    source.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("house transfer selection")?;
    assert_eq!(
        source.continuity.selected_capabilities.as_slice(),
        &capabilities
    );
    // A Channel session with an unjournaled transfer receipt runs the House guard on
    // its first command. An ordinary session skips the activity guard, whose busy path
    // `activity_guard_raid_schedule` covers.
    source.continuity.house_input_pending = Some(true);
    let (inside, status, ack) = transfer_after_busy_guard(
        &h.root,
        TransferGuard::House,
        drive(&owner, source, false),
    )
    .await?;
    assert_eq!(
        status,
        CommandStatus::Accepted,
        "first House transfer must survive a busy house guard"
    );
    assert!(!ack.is_empty());

    assert_eq!(inside.continuity.house_input_pending, Some(true));
    let (outside, status, ack) =
        transfer_after_busy_guard(&h.root, TransferGuard::House, drive(&owner, inside, true))
            .await?;
    assert_eq!(
        status,
        CommandStatus::Accepted,
        "House exit must survive a busy house guard"
    );
    assert!(!ack.is_empty());
    assert_ne!(outside.game_session_id, inside.game_session_id);
    let committed: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_house_transfer_receipts WHERE state=2")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(committed, 2, "each transfer must commit exactly once");
    Ok(())
}

async fn transfer_after_busy_guard<T>(
    root: &crate::durability::DurabilityRoot,
    guard: TransferGuard,
    transfer: impl Future<Output = TestResult<T>>,
) -> TestResult<T> {
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let scenario = TRANSFER_GUARD_BARRIER.scope((guard, barrier.clone()), async {
        let mut transfer = std::pin::pin!(transfer);
        tokio::select! {
            () = barrier.0.notified() => {}
            _ = &mut transfer => return Err("House transfer ended before the guard ran".into()),
        }
        let held = root.issue_ready_semantic_pass().await?;
        let returning = held.run(|_, _| {
            Box::pin(async {
                // Outlast the ordinary one-second guard window.
                tokio::time::sleep(Duration::from_millis(1_300)).await;
                Ok(())
            })
        });
        barrier.1.notify_one();
        let (result, returned) = tokio::join!(transfer, returning);
        returned?;
        result
    });
    tokio::time::timeout(Duration::from_secs(15), scenario).await?
}
