use crate::bestiary_postgres_harness as fixture;
use crate::durability::raid_runner::{CommittedRaidAction, raid_effect_pending_in_transaction};
use crate::durability::raid_schedule::{
    RaidActivitySnapshot, RaidScheduleCandidate, RaidSchedulerCheck,
};
use crate::foundation::{ChannelId, ScopeOwnershipGeneration};
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_gameplay_encounter_rules::raid::{
    AREA_WARNING_LEAD_MS, CHECK_INTERVAL_MS, RaidCatalogue, RaidPolicy,
};
use std::time::Duration;

#[test]
fn raid_scheduler_epoch_zero_fires_at_first_slot() -> fixture::TestResult {
    run("raid_epoch_zero", false)
}

#[test]
fn forced_raid_fires_at_its_slot_while_a_client_waits_for_the_holder() -> fixture::TestResult {
    run("raid_slot_client_waiter", true)
}

fn run(name: &'static str, client_waiting: bool) -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, name, false).await?;
                    let result = exercise(&h, client_waiting).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "epoch zero raid case panicked")?
        .map_err(Into::into)
}

async fn exercise(h: &fixture::Harness, client_waiting: bool) -> fixture::TestResult {
    let world = fixture::scope()?.world_id();
    let channel = ChannelId::decode(&fixture::id(fixture::CHANNEL))?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let bundle = [7_u8; 32];
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world.as_bytes().as_slice()).bind(bundle.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    let reset_epoch = h
        .root
        .active_world_event_epoch(world)
        .await?
        .ok_or("missing boot epoch")?;
    assert_eq!(reset_epoch, 0);

    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    let firing = fixture::id(80);
    let key = ProductionKey::new("raid:badger").map_err(fixture::debug)?;
    let catalogue = RaidCatalogue::embedded().map_err(fixture::debug)?;
    let mut definition = catalogue
        .get(&key)
        .ok_or("missing Badger definition")?
        .select(bundle, firing)
        .map_err(fixture::debug)?
        .definition;
    // Make the first check's roll certain while retaining the production wave.
    definition.policy = RaidPolicy::Random {
        mean_interval_s: u32::try_from(CHECK_INTERVAL_MS / 1_000)?,
        min_gap_s: 0,
    };
    let boot_ms = 1_800_000;
    let mut request = RaidSchedulerCheck {
        world,
        channel,
        generation,
        reset_epoch,
        now_ms: boot_ms,
        bundle_digest: bundle,
        candidates: vec![RaidScheduleCandidate {
            key: key.clone(),
            definition: definition.clone(),
            eligible: !client_waiting,
            calendar: None,
            firing_id: firing,
            global_margin_ms: 0,
            lua: None,
            calendar_window: None,
            defeat_gate: None,
        }],
    };
    let mut wrong_bundle = request.clone();
    wrong_bundle.bundle_digest = [8; 32];
    wrong_bundle.now_ms += 1;
    assert!(
        h.root
            .check_raid_schedules(&authority, &h.node, wrong_bundle)
            .await?
            .firings
            .is_empty()
    );
    assert!(
        h.root
            .check_raid_schedules(&authority, &h.node, request.clone())
            .await?
            .firings
            .is_empty()
    );
    let first_slot: i64 = sqlx::query_scalar("SELECT next_check_at_ms FROM game_world_raid_schedules WHERE world_id=encode($1,'hex')::uuid AND raid_key=$2 AND reset_epoch=0")
        .bind(world.as_bytes().as_slice()).bind(key.as_str()).fetch_one(&h.pool).await?;
    assert_eq!(first_slot, boot_ms + CHECK_INTERVAL_MS);
    let activity = RaidActivitySnapshot {
        world,
        scope: fixture::scope()?,
        generation,
        reset_epoch,
        observed_at_ms: boot_ms,
        players: Some(Vec::new()),
    };
    assert!(h.root.publish_raid_activity_snapshot(&h.node, activity).await?);

    // Drive the scheduler's input clock with paused time. Resume around SQL I/O
    // so Tokio cannot auto-advance the database holder's deadline.
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    tokio::time::advance(Duration::from_millis(u64::try_from(CHECK_INTERVAL_MS - 1)?)).await;
    let before_slot = tokio::time::Instant::now().duration_since(start);
    tokio::time::advance(Duration::from_millis(1)).await;
    let at_slot = tokio::time::Instant::now().duration_since(start);
    tokio::time::resume();
    request.now_ms = boot_ms + i64::try_from(before_slot.as_millis())?;
    request.candidates[0].eligible = true;
    assert!(
        h.root
            .check_raid_schedules(&authority, &h.node, request.clone())
            .await?
            .firings
            .is_empty()
    );
    request.now_ms = boot_ms + i64::try_from(at_slot.as_millis())?;
    let waiter = if client_waiting {
        // Keep a separate connection owner's retry ticket live during the due
        // check. The holder itself is idle and available for a background turn.
        Some(
            crate::durability::DurabilityRoot::with_holder_owner(async { h.root.holder_waiter() })
                .await
                .ok_or("client holder ticket")?,
        )
    } else {
        None
    };
    let outcome = h.root.check_raid_schedules(&authority, &h.node, request.clone()).await?;
    assert_eq!(outcome.firings, [(firing, key)]);
    drop(waiter);
    assert!(
        h.root
            .check_raid_schedules(&authority, &h.node, request)
            .await?
            .firings
            .is_empty()
    );

    // Claim the run before the first wave. For a single-wave raid that
    // wave is also the deadline for a previously unclaimed run.
    let starts_at: i64 = sqlx::query_scalar(
        "SELECT fired_at_ms FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid",
    )
    .bind(firing.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(h.root.advance_raid_run(
        &h.node, firing, channel, generation, definition.clone(), starts_at,
    ).await?.is_none());
    let wave = h
        .root
        .advance_raid_run(
            &h.node,
            firing,
            channel,
            generation,
            definition,
            first_slot + AREA_WARNING_LEAD_MS,
        )
        .await?
        .ok_or("first Badger wave")?;
    assert!(matches!(wave.action, CommittedRaidAction::Wave { .. }));
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    assert!(
        raid_effect_pending_in_transaction(&mut tx, &h.node, &wave, world, reset_epoch, bundle)
            .await?
    );
    tx.rollback().await?;
    Ok(())
}
