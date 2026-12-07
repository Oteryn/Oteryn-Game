//! The sourced Hare raid reaches the Channel runner after the October server save.
use crate::bestiary_postgres_harness::{CHANNEL, Harness, TestResult, WORLD, debug, id, runtime};
use crate::durability::raid_schedule::RaidSchedulerCheck;
use crate::foundation::{ChannelId, ChannelRuntimeV1, ScopeOwnershipGeneration, WorldId};
use crate::node::raid_scheduler::{RaidScheduler, candidates};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_encounter_rules::raid::{CHECK_INTERVAL_MS, RaidCatalogue};
use tokio::sync::Mutex;

#[test]
fn w05d_hare_fires_once_after_the_committed_october_31_save() -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(|e| e.to_string())?
                .block_on(async {
                    let h = Harness::create(admin, "w05d_hare_reset", false).await?;
                    let result = exercise(&h).await;
                    let cleanup = h.cleanup().await;
                    result?;
                    cleanup
                })
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "Hare case thread panicked")?
        .map_err(Box::<dyn std::error::Error>::from)?;
    eprintln!("POSTGRES_CASE_COMPLETED W05d Hare after October 31 save");
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/encounters/raids/catalogue.json"
    ))?;
    let key = "oteryn:raid.kazordoon_raids.the_halloween_hare";
    let record = source["records"]
        .as_array()
        .and_then(|records| records.iter().find(|record| record["key"] == key))
        .ok_or("Hare catalogue record")?;
    let catalogue = RaidCatalogue::from_json(
        &serde_json::json!({ "schema": source["schema"], "records": [record] }).to_string(),
    )
    .map_err(debug)?;

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let bundle = [7; 32];
    let owner = Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            h.node.fact().node_id(),
            generation.get(),
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            ChannelContentPin::test(world),
        )
        .map_err(debug)?,
    );
    let room = crate::content::qualify_native_entry_room(world)?;
    let mut scheduler = RaidScheduler {
        root: &h.root,
        character: &authority,
        node: &h.node,
        runtime: &owner,
        map: None,
        movement_cells: room.movement_cells(),
        world,
        channel,
        generation: generation.get(),
        reset_epoch: 1,
        bundle_digest: Some(bundle),
        active_layers_epoch: None,
        active_layers: Vec::new(),
    };
    let (previous_save, halloween_save, next_save): (i64, i64, i64) = sqlx::query_as(
        "SELECT (extract(epoch FROM TIMESTAMPTZ '2026-10-30 06:00 Europe/Berlin')*1000)::bigint,                 (extract(epoch FROM TIMESTAMPTZ '2026-10-31 06:00 Europe/Berlin')*1000)::bigint,                 (extract(epoch FROM TIMESTAMPTZ '2026-11-01 06:00 Europe/Berlin')*1000)::bigint",
    )
    .fetch_one(&h.pool)
    .await?;
    let activation = halloween_save + 2 * CHECK_INTERVAL_MS;
    for (epoch, activated_at, month) in [
        (1, previous_save, "2026-10"),
        (2, activation, "2026-10"),
        (3, next_save, "2026-11"),
    ] {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp($4::double precision/1000),$5)")
            .bind(world.as_bytes().as_slice())
            .bind(epoch.to_string())
            .bind(bundle.as_slice())
            .bind(activated_at)
            .bind(month)
            .execute(&h.pool)
            .await?;
    }

    eprintln!("POSTGRES_CASE_READY W05d Hare after October 31 save");
    let mut admitted = None;
    for (epoch, now_ms, should_fire) in [
        (1, halloween_save - CHECK_INTERVAL_MS, false),
        (1, halloween_save, false),
        (2, activation, false),
        // A newly admitted schedule starts at its first due scheduler check.
        (2, activation + CHECK_INTERVAL_MS, true),
        (2, activation + CHECK_INTERVAL_MS, false),
        (2, activation + 2 * CHECK_INTERVAL_MS, false),
        (3, next_save, false),
    ] {
        sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch")
            .bind(world.as_bytes().as_slice())
            .bind(epoch.to_string())
            .execute(&h.pool)
            .await?;
        scheduler.reset_epoch = epoch;
        let outcome = scheduler
            .root
            .check_raid_schedules(
                scheduler.character,
                scheduler.node,
                RaidSchedulerCheck {
                    world,
                    channel,
                    generation,
                    reset_epoch: epoch,
                    now_ms,
                    bundle_digest: bundle,
                    candidates: candidates(&catalogue, &scheduler, now_ms, bundle)
                        .map_err(debug)?,
                },
            )
            .await?;
        if should_fire {
            assert_eq!(outcome.firings.len(), 1, "new October 31 save admits the Hare");
            assert_eq!(outcome.firings[0].1.as_str(), key);
            assert_eq!(h.root.due_raid_firings(channel).await?, outcome.firings);
            admitted = Some(outcome.firings[0].0);
        } else {
            assert!(outcome.firings.is_empty(), "epoch {epoch} at {now_ms}");
        }
    }
    let stored: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(firing_id) FROM game_world_raid_firings WHERE world_id=encode($1,'hex')::uuid AND raid_key=$2",
    )
    .bind(world.as_bytes().as_slice())
    .bind(key)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(stored, [admitted.ok_or("October 31 firing")?]);
    Ok(())
}
