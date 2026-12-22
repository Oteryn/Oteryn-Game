//! The sourced Hare raid reaches the Channel runner after the October server save.
use crate::bestiary_postgres_harness::{CHANNEL, Harness, TestResult, WORLD, debug, id, runtime};
use crate::durability::raid_runner::{CommittedRaidAction, RaidPlacementOutcome};
use crate::durability::raid_schedule::RaidSchedulerCheck;
use crate::foundation::{ChannelId, ChannelRuntimeV1, ScopeOwnershipGeneration, WorldId};
use crate::node::raid_scheduler::{RaidScheduler, candidates};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_encounter_rules::raid::{CHECK_INTERVAL_MS, RaidCatalogue};
use tokio::sync::Mutex;

#[test]
fn w05d_hare_replay_keeps_the_original_wave_runnable() -> TestResult {
    run_hare_case("w05d_hare_replay", true, async |h| exercise(h, false).await)
}

#[test]
fn w05d_hare_save_window_survives_berlin_midnight() -> TestResult {
    run_hare_case("w05d_hare_midnight", true, async |h| exercise(h, true).await)
}

#[test]
fn w05d_bundle_holds_hare_after_committed_reset() -> TestResult {
    run_hare_case("w05d_hare_bundle_gate", false, bundle_gate_after_real_reset)
}

fn run_hare_case(
    name: &'static str,
    seed_session: bool,
    exercise: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(|error| error.to_string())?.block_on(async {
                let h = Harness::create_with_admission_seed(admin, name, false, seed_session).await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Hare case thread panicked")?
        .map_err(Box::<dyn std::error::Error>::from)?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

const HARE_KEY: &str = "oteryn:raid.kazordoon_raids.the_halloween_hare";

fn hare_catalogue() -> TestResult<RaidCatalogue> {
    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/encounters/raids/catalogue.json"
    ))?;
    let record = source["records"]
        .as_array()
        .and_then(|records| records.iter().find(|record| record["key"] == HARE_KEY))
        .ok_or("Hare catalogue record")?;
    Ok(RaidCatalogue::from_json(
        &serde_json::json!({ "schema": source["schema"], "records": [record] }).to_string(),
    )
    .map_err(debug)?)
}

async fn exercise(h: &Harness, after_midnight: bool) -> TestResult {
    let catalogue = hare_catalogue()?;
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
        npc_talk: None,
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
        bundle_digest: None,
        active_layers_epoch: None,
        active_layers: Vec::new(),
    };
    let (previous_save, halloween_save, midnight, next_save): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (extract(epoch FROM TIMESTAMPTZ '2026-10-30 10:00 Europe/Berlin')*1000)::bigint,                 (extract(epoch FROM TIMESTAMPTZ '2026-10-31 10:00 Europe/Berlin')*1000)::bigint,                 (extract(epoch FROM TIMESTAMPTZ '2026-11-01 00:00 Europe/Berlin')*1000)::bigint,                 (extract(epoch FROM TIMESTAMPTZ '2026-11-01 10:00 Europe/Berlin')*1000)::bigint",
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
    let firing_at = if after_midnight { midnight } else { activation } + CHECK_INTERVAL_MS;
    let mut admitted = None;
    for (epoch, now_ms, should_fire, replay) in [
        (1, halloween_save - CHECK_INTERVAL_MS, false, false),
        (1, halloween_save, false, false),
        (2, activation, false, false),
        (2, firing_at, true, false),
        (2, firing_at + 1, false, true),
        (2, firing_at + CHECK_INTERVAL_MS, false, false),
        (3, next_save, false, false),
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
            assert_eq!(outcome.firings[0].1.as_str(), HARE_KEY);
            assert_eq!(h.root.due_raid_firings(channel).await?, outcome.firings);
            admitted = Some(outcome.firings[0].0);
        } else {
            assert!(outcome.firings.is_empty(), "epoch {epoch} at {now_ms}");
        }
        if replay && !after_midnight {
            let firing = admitted.ok_or("original Hare firing")?;
            let deadline: i64 = sqlx::query_scalar(
                "SELECT deadline_ms FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid",
            )
            .bind(firing.as_slice()).fetch_one(&h.pool).await?;
            assert!(now_ms < deadline, "the replay must leave time to claim the Hare");
            assert!(h.root.due_raid_firings(channel).await?.iter().any(|(id, _)| *id == firing));
            let raid = catalogue.active().next().ok_or("Hare absent")?;
            let definition = raid.select(bundle, firing).map_err(debug)?.definition;
            let announce = h.root.advance_raid_run(&h.node, firing, channel, generation, definition.clone(), now_ms)
                .await?.ok_or("original firing lost its announcement")?;
            assert!(matches!(announce.action, CommittedRaidAction::Announcement { .. }));
            h.root.acknowledge_raid_effect(&h.node, announce.identity, vec![], now_ms).await?;
            let wave = h.root.advance_raid_run(&h.node, firing, channel, generation, definition, now_ms)
                .await?.ok_or("original firing lost its wave")?;
            let CommittedRaidAction::Wave { creatures, .. } = wave.action else {
                return Err("original firing did not emit its wave after replay".into());
            };
            assert!(!creatures.is_empty());
            h.root.acknowledge_raid_effect(&h.node, wave.identity,
                creatures.into_iter().map(|creature| RaidPlacementOutcome { identity: creature.identity, placed: true }).collect(), now_ms).await?;
        }
    }
    let stored: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(firing_id) FROM game_world_raid_firings WHERE world_id=encode($1,'hex')::uuid AND raid_key=$2",
    )
    .bind(world.as_bytes().as_slice())
    .bind(HARE_KEY)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(stored, [admitted.ok_or("October 31 firing")?]);
    Ok(())
}


async fn bundle_gate_after_real_reset(h: &Harness) -> TestResult {
    use crate::durability::runtime_scope_assignment::{AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey};
    use crate::foundation::RuntimeScopeRefV1;

    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let scope = RuntimeScopeRefV1::channel(world, channel);
    // This fixture starts without a session or readiness. Seed the guard the replacement fences.
    crate::bestiary_postgres_harness::publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, scope)
        .await?;
    let (_, pin) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!("../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json")),
        );
    let room = pin.qualified_room();
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    let map = room.movement_cells().scope().map_revision.as_str();
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    // A native reset with an empty House proof needs a World without Houses. The
    // production activation registers the whole authored catalogue.
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
        .bind(server.as_slice()).bind(client.as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;
    assert!(sqlx::query_scalar::<_, bool>("SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)")
        .bind(world.as_bytes().as_slice()).bind(server.as_slice()).bind(map).bind(client.as_slice()).bind(frame.as_slice()).fetch_one(&h.pool).await?);
    assert!(sqlx::query_scalar::<_, bool>("SELECT game_world_reset_publish(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'[]'::jsonb,1)")
        .bind(world.as_bytes().as_slice()).bind(server.as_slice()).bind(map).bind(client.as_slice()).bind(frame.as_slice()).fetch_one(&h.pool).await?);
    let predecessor = h.root.read_runtime_scope_predecessor(scope).await.map_err(debug)?.ok_or("reset predecessor")?;
    let AssignmentOutcome::Committed(receipt) = h
        .writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([9; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?
    else {
        return Err("replacement assignment did not commit".into());
    };
    let assignment = receipt.assignment;
    let holder = assignment.holder.ok_or("replacement assignment holder")?;

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let reset = h.root.retiring_world_reset(world).await?.ok_or("retiring reset")?;
    let epoch = h.root.finish_world_reset(&authority, &h.node, &reset, room, room)
        .await.map_err(debug)?.ok_or("reset did not commit")?;
    assert_eq!(h.root.active_world_event_epoch(world).await?, Some(epoch));
    let now_ms: i64 = sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000)::bigint")
        .fetch_one(&h.pool).await?;
    let runtime = Mutex::new(
        ChannelRuntimeV1::from_committed_scope_assignment(
            assignment.scope,
            holder.node_id(),
            holder.registration_revision(),
            assignment.ownership_generation,
            assignment.source_revision,
            &assignment.decision_identity,
            8,
            ChannelContentPin::test(world),
        )
        .map_err(debug)?,
    );
    let scheduler = RaidScheduler {
        npc_talk: None,
        root: &h.root, character: &authority, node: &h.node, runtime: &runtime, map: None,
        movement_cells: room.movement_cells(), world, channel,
        generation: assignment.ownership_generation, reset_epoch: epoch,
        bundle_digest: Some(server), active_layers_epoch: None, active_layers: Vec::new(),
    };
    assert!(candidates(&hare_catalogue()?, &scheduler, now_ms, server).map_err(debug)?.is_empty(),
        "a configured bundle must hold the Hare even with an already committed epoch");
    Ok(())
}
