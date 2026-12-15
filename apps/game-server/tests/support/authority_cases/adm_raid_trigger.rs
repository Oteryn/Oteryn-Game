use crate::bestiary_postgres_harness::{
    CHANNEL, Harness, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use crate::durability::raid_runner::CommittedRaidAction;
use crate::durability::raid_schedule::{
    OperatorRaidTarget, OperatorRaidTrigger, OperatorRaidTriggerError, RaidScheduleCandidate,
    RaidSchedulerCheck,
};
use crate::durability::{CheckoutOutcome, DB_PASS_DEADLINE, DurabilityRoot};
use crate::foundation::{ChannelId, ScopeOwnershipGeneration, WorldId};
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_gameplay_encounter_rules::raid::RaidCatalogue;
use sqlx::{Acquire, Postgres, pool::PoolConnection};
use std::time::Duration;
use tokio::time::Instant;

#[test]
fn adm_raid_trigger_commit_makes_a_catalog_wave_visible_to_the_channel_runner() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            let run = || -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create(admin, "adm_raid_trigger", false).await?;
                    let result = exercise(&h).await;
                    let cleanup = h.cleanup().await;
                    result?;
                    cleanup
                })
            };
            run().map_err(debug)
        })?
        .join()
        .map_err(|_| "raid trigger PostgreSQL thread failed")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    h.root.await_ready().await?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD))?;
    let channel = ChannelId::decode(&id(CHANNEL))?;
    let generation = ScopeOwnershipGeneration::new(1)?;
    let firing_id = id(80);
    let key = ProductionKey::new("raid:badger")?;
    let catalogue = RaidCatalogue::embedded()?;
    let selected = catalogue
        .get(&key)
        .ok_or("missing catalog raid")?
        .select([7; 32], firing_id)?;

    sqlx::query(
        "INSERT INTO game_world_reset_epochs
         (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,
          calendar,calendar_revision,activated_at,reset_month)
         VALUES (encode($1,'hex')::uuid,1,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')",
    )
    .bind(world.as_bytes().as_slice())
    .bind([7_u8; 32].as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;

    // The normal checker opens a current schedule but no attempt is due at initialization.
    h.root.await_ready().await?;
    let outcome = h
        .root
        .check_raid_schedules(
            &authority,
            &h.node,
            RaidSchedulerCheck {
                world,
                channel,
                generation,
                reset_epoch: 1,
                now_ms: 0,
                bundle_digest: [7; 32],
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
    h.root.await_ready().await?;
    assert!(h.root.due_raid_firings(channel).await?.is_empty());

    let request = || OperatorRaidTrigger {
        world,
        channel,
        generation,
        reset_epoch: 1,
        bundle_digest: [7; 32],
        key: &key,
        firing_id,
    };
    let mut connection = holder(&h.root).await?;
    let mut tx = connection.begin().await?;
    let mut stale = request();
    stale.generation = ScopeOwnershipGeneration::new(2)?;
    assert!(matches!(
        h.root
            .prepare_operator_raid_trigger(&mut tx, &authority, &h.node, &catalogue, stale)
            .await,
        Err(OperatorRaidTriggerError::StaleBinding)
    ));
    tx.rollback().await?;

    let mut tx = connection.begin().await?;
    let prepared = h
        .root
        .prepare_operator_raid_trigger(&mut tx, &authority, &h.node, &catalogue, request())
        .await?;
    assert_eq!(
        prepared.targets(),
        &[OperatorRaidTarget {
            channel,
            generation
        }]
    );
    assert!(prepared.before().latest_firing.is_none());
    prepared.apply().await?;
    tx.rollback().await?;
    connection.return_to_pool().await;
    h.root.await_ready().await?;
    assert!(h.root.due_raid_firings(channel).await?.is_empty());

    let mut connection = holder(&h.root).await?;
    let mut tx = connection.begin().await?;
    let prepared = h
        .root
        .prepare_operator_raid_trigger(&mut tx, &authority, &h.node, &catalogue, request())
        .await?;
    let fired_at_ms = prepared.firing()?.fired_at_ms;
    let due_ms = fired_at_ms + i64::from(selected.definition.waves[0].delay_ms);
    prepared.apply().await?;
    tx.commit().await?;
    connection.return_to_pool().await;

    h.root.await_ready().await?;
    assert_eq!(
        h.root.due_raid_firings(channel).await?,
        vec![(firing_id, key)]
    );
    // Claim this persistent raid before its single wave reaches the cutoff.
    h.root.await_ready().await?;
    assert!(
        h.root
            .advance_raid_run(
                &h.node,
                firing_id,
                channel,
                generation,
                selected.definition.clone(),
                fired_at_ms,
            )
            .await?
            .is_none()
    );
    h.root.await_ready().await?;
    let step = h
        .root
        .advance_raid_run(
            &h.node,
            firing_id,
            channel,
            generation,
            selected.definition.clone(),
            due_ms,
        )
        .await?
        .ok_or("no wave from the committed operator trigger")?;
    let CommittedRaidAction::Wave { creatures, .. } = &step.action else {
        return Err(format!("expected a catalog wave, got {:?}", step.action).into());
    };
    let want: usize = selected.definition.waves[0]
        .entries
        .iter()
        .map(|entry| usize::from(entry.count))
        .sum();
    assert_eq!(creatures.len(), want);
    assert_eq!(step.identity.firing_id, firing_id);
    assert_eq!(step.identity.channel, channel);
    assert_eq!(step.identity.generation, generation);

    h.root.await_ready().await?;
    let replay = h
        .root
        .advance_raid_run(
            &h.node,
            firing_id,
            channel,
            generation,
            selected.definition,
            due_ms,
        )
        .await?
        .ok_or("no retained wave")?;
    assert!(replay.replayed);
    assert_eq!(replay.identity, step.identity);
    assert_eq!(replay.action, step.action);
    Ok(())
}

async fn holder(root: &DurabilityRoot) -> TestResult<PoolConnection<Postgres>> {
    let deadline = Instant::now() + DB_PASS_DEADLINE;
    loop {
        let now = Instant::now();
        match root.checkout_ready().checkout_outcome() {
            CheckoutOutcome::Acquired(connection) => return Ok(connection),
            CheckoutOutcome::Failed(error) => return Err(error.into()),
            CheckoutOutcome::Busy(_) if now < deadline => {
                root.wait_holder_retry(now, (now + Duration::from_millis(25)).min(deadline))
                    .await;
            }
            CheckoutOutcome::Busy(error) => return Err(debug(error).into()),
        }
    }
}
