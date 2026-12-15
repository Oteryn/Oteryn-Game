use super::{
    Harness, ProductionKey, RaidCatalogue, ScopeOwnershipGeneration, SelectedRaid, TestResult,
    debug, id, run_case, seed_reset,
};
use crate::durability::raid_schedule::{
    OperatorRaidTrigger, RaidScheduleCandidate, RaidSchedulerCheck,
};
use crate::durability::{CheckoutOutcome, DB_PASS_DEADLINE};
use crate::gameplay_transport::{ComposedFreshAdmission, raid_live::RaidEffectProgress};
use sqlx::Acquire;
use std::time::Duration;
use tokio::time::Instant;

pub(super) const CASE: &str = "adm_raid_trigger_native";

#[test]
fn adm_raid_trigger_spawns_catalog_creatures_through_the_live_raid_driver() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let key = ProductionKey::new("raid:badger")?;
    let catalogue = RaidCatalogue::embedded()?;
    let definition = catalogue
        .get(&key)
        .ok_or("catalog raid")?
        .select([7; 32], id(91))?
        .definition;
    let count = definition
        .waves
        .iter()
        .flat_map(|wave| &wave.entries)
        .map(|entry| usize::from(entry.count))
        .sum();
    run_case(CASE, "raid:badger", count, false)
}

pub(super) async fn commit_and_observe(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &ProductionKey,
    catalogue: &RaidCatalogue,
    selected: &SelectedRaid,
    firing_id: [u8; 16],
    bundle_digest: [u8; 32],
) -> TestResult {
    seed_reset(harness, owner, bundle_digest).await?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let outcome = harness
        .root
        .check_raid_schedules(
            owner.character,
            &harness.node,
            RaidSchedulerCheck {
                world: owner.world_id,
                channel: owner.channel_id,
                generation,
                reset_epoch: owner.reset_epoch,
                bundle_digest,
                now_ms: 0,
                candidates: vec![RaidScheduleCandidate {
                    key: key.clone(),
                    definition: selected.definition.clone(),
                    eligible: true,
                    calendar: None,
                    firing_id,
                    global_margin_ms: 0,
                    lua: None,
                    calendar_window: None,
                    defeat_gate: None,
                }],
            },
        )
        .await?;
    assert!(outcome.firings.is_empty());
    assert!(
        harness
            .root
            .due_raid_firings(owner.channel_id)
            .await?
            .is_empty()
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .raid_creatures(firing_id)
            .map_err(debug)?
            .is_empty()
    );

    let (fired_at_ms, due_ms) = {
        let deadline = Instant::now() + DB_PASS_DEADLINE;
        let mut connection = loop {
            let now = Instant::now();
            match harness.root.checkout_ready().checkout_outcome() {
                CheckoutOutcome::Acquired(connection) => break connection,
                CheckoutOutcome::Failed(error) => return Err(error.into()),
                CheckoutOutcome::Busy(_) if now < deadline => {
                    harness
                        .root
                        .wait_holder_retry(now, (now + Duration::from_millis(25)).min(deadline))
                        .await;
                }
                CheckoutOutcome::Busy(error) => return Err(debug(error)),
            }
        };
        let mut tx = connection.begin().await?;
        let prepared = harness
            .root
            .prepare_operator_raid_trigger(
                &mut tx,
                owner.character,
                &harness.node,
                catalogue,
                OperatorRaidTrigger {
                    world: owner.world_id,
                    channel: owner.channel_id,
                    generation,
                    reset_epoch: owner.reset_epoch,
                    bundle_digest,
                    key,
                    firing_id,
                },
            )
            .await?;
        let wave = selected.definition.waves.first().ok_or("catalog wave")?;
        let fired_at_ms = prepared.firing()?.fired_at_ms;
        let due_ms = fired_at_ms + i64::from(wave.delay_ms);
        prepared.apply().await?;
        tx.commit().await?;
        connection.return_to_pool().await;
        (fired_at_ms, due_ms)
    };
    let due = harness.root.due_raid_firings(owner.channel_id).await?;
    assert_eq!(due, [(firing_id, key.clone())]);
    let mut progress = RaidEffectProgress::default();
    // The persistent badger wave falls on the claim deadline. The live
    // worker first claims the firing when it becomes visible.
    owner
        .drive_raid_firing(
            due[0].0,
            &due[0].1,
            catalogue,
            bundle_digest,
            fired_at_ms,
            &mut progress,
        )
        .await
        .map_err(|()| "operator firing could not be claimed")?;
    owner
        .drive_raid_firing(
            due[0].0,
            &due[0].1,
            catalogue,
            bundle_digest,
            due_ms,
            &mut progress,
        )
        .await
        .map_err(|()| "committed operator trigger did not reach the live driver")?;
    let runtime = owner.runtime.lock().await;
    let actors = runtime.raid_creatures(firing_id).map_err(debug)?;
    let expected: usize = selected.definition.waves[0]
        .entries
        .iter()
        .map(|entry| usize::from(entry.count))
        .sum();
    assert_eq!(actors.len(), expected);
    assert!(actors.iter().all(|status| status.alive));
    Ok(())
}
