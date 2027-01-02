use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::raid_schedule::RaidSchedulerCheck;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId, ScopeOwnershipGeneration};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::item_view::SessionItemView;
use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
use crate::map::overlay::TilePos;
use crate::map::view;
use oteryn_protocol_oteryn::world_map::decode_world_map_snapshot;

#[test]
fn f_w05d_cake_opens_bridge_then_final_layer_expires_at_1115_and_completes_at_1116() -> TestResult {
    const NAME: &str =
        "f_w05d_cake_opens_bridge_then_final_layer_expires_at_1115_and_completes_at_1116";
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        eprintln!("POSTGRES_CASE_COMPLETED {NAME} route_less=true");
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "w05d_cake_window", true, false)
                    .await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Cake window thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world = deps.admitted.world_id;
    let channel = deps.admitted.channel_id;
    let world_id = world.as_bytes().as_slice();
    let channel_id = channel.as_bytes().as_slice();
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active Cake content")?;
    let native = active.native_gameplay().ok_or("native Cake gameplay")?;
    // Crystal 201189f8 data-global/scripts/lib/a_piece_of_cake_config.lua:249-255.
    let bridge = TilePos {
        x: 33303,
        y: 32059,
        floor: -7,
    };
    let start = TilePos { y: 32060, ..bridge };
    let terrain = super::source_world_crop::world(
        TilePos {
            x: 33300,
            y: 32052,
            ..bridge
        },
        TilePos { x: 33306, ..start },
        start,
        native,
    )?;
    let cells = terrain
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        pin.qualified_room(),
        &terrain,
        world,
        &cells,
    )?;
    let content = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (i32::from(start.x), i32::from(start.y), 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        content,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
    owner.reset_epoch = 1;
    let map = owner.bundle_map().ok_or("Cake bridge map")?;
    let bundle = map.overlay.base().digest();

    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world_id).bind(channel_id).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(world_id).bind(channel_id).bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice())
        .execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_epochs
        (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        VALUES(encode($1,'hex')::uuid,1,$2,$3,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2026-02-21 09:00:00+00','2026-02')")
        .bind(world_id).bind(bundle.as_slice()).bind(terrain.map_revision())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice())
        .execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world_id)
        .execute(&h.pool)
        .await?;

    // Crystal 201189f8 data-global/scripts/lib/a_piece_of_cake_config.lua:97-118,374-383
    // requires both 200-goal counters. Seed the historical contribution checkpoint
    // while leaving the phase trigger in charge of advancing to stage two.
    let mut seed = h.pool.begin().await?;
    sqlx::query(
        "ALTER TABLE game_cake_world_progress DISABLE TRIGGER game_cake_progress_admission",
    )
    .execute(&mut *seed)
    .await?;
    sqlx::query("INSERT INTO game_cake_world_progress VALUES(encode($1,'hex')::uuid,2026,199,200)")
        .bind(world_id)
        .execute(&mut *seed)
        .await?;
    let stage =
        || sqlx::query_scalar::<_, i16>("SELECT stage FROM game_cake_phases WHERE event_year=2026");
    assert_eq!(stage().fetch_optional(&mut *seed).await?, None);
    sqlx::query("UPDATE game_cake_world_progress SET substances=200 WHERE event_year=2026")
        .execute(&mut *seed)
        .await?;
    assert_eq!(stage().fetch_one(&mut *seed).await?, 2);
    sqlx::query("ALTER TABLE game_cake_world_progress ENABLE TRIGGER game_cake_progress_admission")
        .execute(&mut *seed)
        .await?;
    seed.commit().await?;

    assert!(owner.refresh_cake_world_map().await);
    let tile = view::compose_tile(&map.overlay, &map.facts, bridge)
        .map_err(debug)?
        .ok_or("bridge tile")?;
    let [deck] = tile.entries.as_slice() else {
        return Err("one deck item on the bridge tile".into());
    };
    assert_eq!(deck.facts.appearance_id, 48227);
    assert!(terrain.enterable(bridge));
    let mut map_view = SessionMapView::default();
    let mut item_view = SessionItemView::resume(Default::default()).with_map_view();
    let observed = owner
        .observe_world_map(deps.actor, &mut map_view, &mut item_view)
        .await
        .ok_or("world map observer")?
        .map_err(debug)?
        .ok_or("Cake map snapshot")?;
    let MapUpdate::Snapshot(snapshot) = observed else {
        return Err("initial world map snapshot".into());
    };
    let wire = decode_world_map_snapshot(&snapshot.payload).map_err(debug)?;
    let crossing = wire
        .tiles
        .iter()
        .find(|tile| {
            tile.position.x == i32::from(bridge.x) && tile.position.y == i32::from(bridge.y)
        })
        .ok_or("visible bridge crossing")?;
    // tools/content-schema/native-gameplay/cake-bridge-identity.json:3 records the pinned Item.
    let [deck] = crossing.items.as_slice() else {
        return Err("one wire deck item".into());
    };
    assert_eq!(deck.appearance_id, 48227);

    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let now = sqlx::query_scalar::<_, i64>(
        "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
    )
    .fetch_one(&h.pool)
    .await?;
    let settle = |now_ms| {
        h.root.check_raid_schedules(
            &authority,
            &h.node,
            RaidSchedulerCheck {
                world,
                channel: deps.admitted.channel_id,
                generation,
                reset_epoch: 1,
                now_ms,
                bundle_digest: bundle,
                candidates: Vec::new(),
            },
        )
    };
    let phase = || {
        sqlx::query_as::<_, (i16, i16, i16, bool, bool, Option<String>)>(
            "SELECT stage,layer,layer_progress,window_opened_at IS NOT NULL,pending_bonus,
         completed_reset_epoch::text FROM game_cake_phases WHERE event_year=2026",
        )
    };

    // Crystal 201189f8 data-global/scripts/globalevents/globalevents_cake_eating_window.lua:29-80.
    // Each checkpoint has the actual immutable receipt count for its round.
    for (round, bites) in [(1_i32, 1115_i32), (2, 1116)] {
        let mut tx = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_cake_bite_receipts
            (game_session_id,command_id,character_id,world_id,event_year,window_generation,layer,placement,
             source_item,progress_after,before_revision,intent)
            SELECT encode($1,'hex')::uuid,(($4::int-1)*1116+n)::numeric,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
               2026,$4::int,4,$6 || int8send(n::bigint),12085,n,0,'\\x01'::bytea
            FROM generate_series(1,$5::int) n")
            .bind(deps.admitted.game_session_id.as_bytes().as_slice())
            .bind(id(41).as_slice()).bind(world_id).bind(round).bind(bites)
            .bind(bundle.as_slice()).execute(&mut *tx).await?;
        sqlx::query(
            "UPDATE game_cake_phases SET layer=4,window_generation=$1::int,layer_progress=$2::int,
            window_opened_at=statement_timestamp()-interval '31 minutes',
            window_ends_at=statement_timestamp()-interval '1 minute' WHERE event_year=2026",
        )
        .bind(round)
        .bind(bites)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        assert!(settle(now + i64::from(round)).await?.firings.is_empty());
        if round == 1 {
            assert_eq!(
                phase().fetch_one(&h.pool).await?,
                (2, 4, 1115, false, false, None)
            );
            // The World reads the same phase for its news.
            let seen = h.root.read_cake_view(world).await?.ok_or("Cake view")?;
            assert_eq!((seen.year, seen.substances, seen.golems), (2026, 200, 200));
            let phase = seen.phase.ok_or("Cake view phase")?;
            assert_eq!((phase.eaten, phase.window, phase.bites), (3, 1, 1115));
            assert!(!phase.eating && !phase.bonus && !phase.ended);
        }
    }
    assert_eq!(
        phase().fetch_one(&h.pool).await?,
        (3, 4, 1116, false, true, Some("1".to_owned()))
    );
    let seen = h.root.read_cake_view(world).await?.ok_or("Cake view")?;
    let done = seen.phase.ok_or("Cake view phase")?;
    assert_eq!((done.eaten, done.window, done.bites), (4, 2, 1116));
    assert!(settle(now + 3).await?.firings.is_empty());
    assert_eq!(
        phase().fetch_one(&h.pool).await?,
        (3, 4, 1116, false, true, Some("1".to_owned()))
    );
    assert!(!h.root.cake_brutus_present(world).await?);
    Ok(())
}
