use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, FreshAdmissionStore, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1;
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;

#[test]
fn f_w05d_baker_wire_refuses_wrong_ingredient_and_closed_stage() -> TestResult {
    const NAME: &str = "f_w05d_baker_wire_refuses_wrong_ingredient_and_closed_stage";
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        eprintln!("POSTGRES_CASE_COMPLETED {NAME} route_less=true");
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "w05d_baker_wire", true, false)
                    .await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Baker wire thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let room = pin.qualified_room();
    let start = room.entry_start();
    let x = u16::try_from(start.x)?;
    let y = u16::try_from(start.y)?;
    let terrain = crate::map::spell_tiles::tests::movement_arena::rectangle(
        (x, y),
        (x + 2, y + 2),
        -i8::try_from(start.floor)?,
    );
    let cells = terrain
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(room, &terrain, world, &cells)?;
    let mut deps = Dependencies::with_content(
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        ),
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.combat_room = Some(room);
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = controller.active();
    owner.movement_cells = (&cells).into();
    owner.reset_epoch = 1;
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    assert!(admitted.item_fence.is_some());
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[CAPABILITY_NPC_SERVICE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
    )
    .ok_or("NPC wire capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_NPC_SERVICE_V1)
    );
    let [biff] =
        super::classic_quests_fixtures::install(&owner, &admitted, ["oteryn:npc.biff_the_baker"])
            .await?;
    super::item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3599", 10)]).await?;

    sqlx::query("INSERT INTO game_world_reset_epochs
        (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        VALUES(encode($1,'hex')::uuid,1,$2,'baker-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2026-02-21 05:00:00+00','2026-02')")
        .bind(world.as_bytes().as_slice()).bind([7_u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_event_epochs
        (world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys)
        VALUES (encode($1,'hex')::uuid,1,true,'A Piece of Cake is active.',1,ARRAY['piece_of_cake'])")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;

    // Crystal 201189f8 data-global/npc/biff_the_baker.lua:70-89 checks the stage
    // and requires Sweet and Sugary Substance even if the player carries other sweets.
    super::qc_npc_programmes_fixtures::with_wire(&owner, &mut admitted, biff, async |wire| {
        wire.greet().await?;
        wire.line(
            "deliver",
            "You don't have any Sweet and Sugary Substances on you. Go defeat some Cake Golems!",
        )
        .await
    })
    .await?;
    let progress = h
        .root
        .cake_world_progress(world, 1)
        .await?
        .ok_or("opened Cake occurrence")?;
    assert_eq!((progress.substances, progress.golems), (0, 0));
    assert_eq!(quantity(h, "oteryn:item.tibia.i3599").await?, 10);

    super::questpc7_friends_fixtures::mint(&owner, &admitted, 12143, 1, 6001).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "ALTER TABLE game_cake_world_progress DISABLE TRIGGER game_cake_progress_admission",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE game_cake_world_progress SET substances=200,golems=200 WHERE event_year=2026",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query("ALTER TABLE game_cake_world_progress ENABLE TRIGGER game_cake_progress_admission")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    super::qc_npc_programmes_fixtures::with_wire(&owner, &mut admitted, biff, async |wire| {
        wire.greet().await?;
        wire.line(
            "deliver",
            "I'm not collecting anything right now, but thanks for asking!",
        )
        .await
    })
    .await?;
    let progress = h
        .root
        .cake_world_progress(world, 1)
        .await?
        .ok_or("completed Cake progress")?;
    assert_eq!((progress.substances, progress.golems), (200, 200));
    assert_eq!(quantity(h, "oteryn:item.tibia.i12143").await?, 1);
    let burns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_consume_transform_records WHERE recipe='oteryn:cake.baker-substances'",
    ).fetch_one(&h.pool).await?;
    assert_eq!(burns, 0);
    Ok(())
}

async fn quantity(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
    ).bind(key).fetch_one(&h.pool).await?)
}
