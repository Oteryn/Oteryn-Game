use crate::bestiary_postgres_harness::{
    CHANNEL, Harness, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use crate::durability::raid_schedule::RaidSchedulerCheck;
use crate::foundation::{ChannelId, ChannelRuntimeV1, ScopeOwnershipGeneration, WorldId};
use crate::node::raid_scheduler::{RaidScheduler, candidates};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_encounter_rules::raid::{CHECK_INTERVAL_MS, RaidCatalogue};
use tokio::sync::Mutex;

#[test]
fn seasonal_raids_fire_once_per_committed_berlin_save() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let exercise = || -> TestResult {
                runtime()?.block_on(async {
                    let harness = Harness::create(admin, "seasonal_raid_save", false).await?;
                    let result = check_seasons(&harness).await;
                    let cleanup = harness.cleanup().await;
                    result?;
                    cleanup
                })
            };
            exercise().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "seasonal raid test thread failed")?
        .map_err(Box::<dyn std::error::Error>::from)?;
    eprintln!("POSTGRES_CASE_COMPLETED seasonal_raids_fire_once_per_committed_berlin_save");
    Ok(())
}

async fn check_seasons(harness: &Harness) -> TestResult {
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let runtime = Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            harness.node.fact().node_id(),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            ChannelContentPin::test(world),
        )
        .map_err(debug)?,
    );
    let room = crate::content::qualify_native_entry_room(world)?;
    let bundle = [7; 32];
    let mut scheduler = RaidScheduler {
        root: &harness.root,
        character: &authority,
        node: &harness.node,
        runtime: &runtime,
        npc_talk: None,
        map: None,
        movement_cells: room.movement_cells(),
        world,
        channel,
        generation: 1,
        reset_epoch: 0,
        bundle_digest: Some(bundle),
        active_layers_epoch: None,
        active_layers: Vec::new(),
    };
    let catalogue = RaidCatalogue::embedded().map_err(debug)?;
    let pumpkin = repeating_pumpkin()?;
    const HOUR_MS: i64 = 3_600_000;
    const DAY_MS: i64 = 86_400_000;
    for (catalogue, key, first_save_utc, days) in [
        (
            &catalogue,
            "oteryn:raid.raid.undead_jester_invasion",
            "2026-04-01 08:00:00+00",
            14,
        ),
        (
            &catalogue,
            "oteryn:raid.raid.grynch_clan_goblin_invasion",
            "2026-12-20 09:00:00+00",
            8,
        ),
        // Before the next save this raid also returns every four hours.
        (&pumpkin, PUMPKIN, "2027-10-31 09:00:00+00", 3),
    ] {
        let save_ms: i64 =
            sqlx::query_scalar("SELECT (extract(epoch FROM $1::text::timestamptz)*1000)::bigint")
                .bind(first_save_utc)
                .fetch_one(&harness.pool)
                .await?;
        for (offset, activate, fires) in [
            (-2 * CHECK_INTERVAL_MS, true, false),
            (-CHECK_INTERVAL_MS, false, false),
            (0, false, false),
            // A committed save admits the raid one check interval later.
            (0, true, false),
            (CHECK_INTERVAL_MS, false, true),
            (2 * CHECK_INTERVAL_MS, false, false),
            (4 * HOUR_MS - 1, false, false),
            (4 * HOUR_MS + CHECK_INTERVAL_MS, false, key == PUMPKIN),
            (8 * HOUR_MS - 1, false, false),
            // The last four-hour slot of the save day.
            (DAY_MS - CHECK_INTERVAL_MS, false, key == PUMPKIN),
            (DAY_MS, true, false),
            (DAY_MS + CHECK_INTERVAL_MS, false, true),
            ((days - 1) * DAY_MS, true, false),
            ((days - 1) * DAY_MS + CHECK_INTERVAL_MS, false, true),
            (days * DAY_MS, true, false),
            (days * DAY_MS + CHECK_INTERVAL_MS, false, false),
        ] {
            let now_ms = save_ms + offset;
            if activate {
                scheduler.reset_epoch += 1;
                activate_epoch(harness, world, scheduler.reset_epoch, bundle, now_ms).await?;
            }
            let proposals = candidates(catalogue, &scheduler, now_ms, bundle).map_err(debug)?;
            let candidate = proposals
                .into_iter()
                .find(|proposal| proposal.key.as_str() == key)
                .ok_or("seasonal raid missing from bundle candidates")?;
            let outcome = harness
                .root
                .check_raid_schedules(
                    &authority,
                    &harness.node,
                    RaidSchedulerCheck {
                        world,
                        channel,
                        generation,
                        reset_epoch: scheduler.reset_epoch,
                        now_ms,
                        bundle_digest: bundle,
                        candidates: vec![candidate],
                    },
                )
                .await?;
            let actual = outcome
                .firings
                .iter()
                .map(|(_, raid)| raid.as_str())
                .collect::<Vec<_>>();
            let expected = fires.then_some(key).into_iter().collect::<Vec<_>>();
            assert_eq!(
                actual, expected,
                "{key} at {first_save_utc} plus {offset}ms, activate={activate}"
            );
        }
    }
    Ok(())
}

const PUMPKIN: &str = "oteryn:raid.northern_darama_raids.the_mutated_pumpkin";

/// The retained record with the four-hour cadence its schedule observations name.
fn repeating_pumpkin() -> TestResult<RaidCatalogue> {
    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/encounters/raids/catalogue.json"
    ))?;
    let mut record = source["records"]
        .as_array()
        .ok_or("catalogue records")?
        .iter()
        .find(|record| record["key"] == PUMPKIN)
        .ok_or("Mutated Pumpkin record")?
        .clone();
    let window = record["schedule"]["window"].clone();
    record["active"] = true.into();
    record["inactive_reasons"] = serde_json::json!([]);
    record["schedule"] =
        serde_json::json!({"kind": "save_interval", "interval_ms": 14_400_000, "window": window});
    let source = serde_json::json!({"schema": source["schema"], "records": [record]});
    Ok(RaidCatalogue::from_json(&source.to_string()).map_err(debug)?)
}

async fn activate_epoch(
    harness: &Harness,
    world: WorldId,
    epoch: u64,
    bundle: [u8; 32],
    now_ms: i64,
) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    let world = world.as_bytes().as_slice();
    let epoch = i64::try_from(epoch)?;
    sqlx::query(
        "INSERT INTO game_world_reset_epochs
         (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,
          calendar,calendar_revision,activated_at,reset_month)
         VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,
                'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp($4::double precision/1000),'1970-01')",
    )
    .bind(world)
    .bind(epoch)
    .bind(bundle.as_slice())
    .bind(now_ms)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2)
         ON CONFLICT(world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch",
    )
    .bind(world)
    .bind(epoch)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
