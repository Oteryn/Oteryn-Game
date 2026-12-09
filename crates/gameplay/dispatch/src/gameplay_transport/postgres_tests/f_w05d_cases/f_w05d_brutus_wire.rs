use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, FreshAdmissionStore, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1;
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;

#[test]
fn f_w05d_brutus_wire_refuses_unqualified_player_then_awards_each_category_once() -> TestResult {
    const NAME: &str =
        "f_w05d_brutus_wire_refuses_unqualified_player_then_awards_each_category_once";
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        eprintln!("POSTGRES_CASE_COMPLETED {NAME} route_less=true");
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "w05d_brutus_wire", true, false)
                    .await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Brutus wire thread panicked")??;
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
    let [brutus] =
        super::classic_quests_fixtures::install(&owner, &admitted, ["oteryn:npc.brutus_the_baker"])
            .await?;
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;

    // Seed the completed world after the qualifying save, and a character who
    // still lacks the fifth city. Neither reward nor its receipt is seeded.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_cake_world_progress VALUES(encode($1,'hex')::uuid,2026,200,200)")
        .bind(world.as_bytes().as_slice())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_cake_phases(world_id,event_year,stage,layer,brutus_present)
        VALUES(encode($1,'hex')::uuid,2026,3,4,true)",
    )
    .bind(world.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_cake_errands(world_id,event_year,character_id,armed,cities)
        VALUES(encode($1,'hex')::uuid,2026,encode($2,'hex')::uuid,true,15)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    const REFUSAL: &str =
        "You have not earned this reward, already claimed it this year, or cannot carry it.";
    let claims = || {
        sqlx::query_as::<_, (i16, String)>(
            "SELECT category,reward_key FROM game_cake_reward_claims ORDER BY category",
        )
    };
    super::qc_npc_programmes_fixtures::with_wire(&owner, &mut admitted, brutus, async |wire| {
        wire.greet().await?;
        wire.line("cabinet", REFUSAL).await?;
        wire.line("blueberry", REFUSAL).await?;
        Ok(())
    })
    .await?;
    assert!(claims().fetch_all(&h.pool).await?.is_empty());
    let flags = || {
        sqlx::query_as::<_, (i16, bool, bool)>(
            "SELECT cities,item_claimed,cupcake_claimed FROM game_cake_errands WHERE event_year=2026",
        )
    };
    assert_eq!(flags().fetch_one(&h.pool).await?, (15, false, false));
    sqlx::query("UPDATE game_cake_errands SET cities=31 WHERE event_year=2026")
        .execute(&h.pool)
        .await?;
    // Crystal 201189f8 data-global/npc/brutus_the_baker.lua:59-162 gives one
    // choice from each annual category and records its claim separately.
    super::qc_npc_programmes_fixtures::with_wire(&owner, &mut admitted, brutus, async |wire| {
        wire.greet().await?;
        wire.line("cabinet", "Here it is. Handle it with care.")
            .await?;
        wire.line("blueberry", "Here it is. Enjoy your meal!")
            .await?;
        wire.line("backpack", REFUSAL).await?;
        wire.line("lemon", REFUSAL).await?;
        Ok(())
    })
    .await?;
    assert_eq!(flags().fetch_one(&h.pool).await?, (31, true, true));
    let expected = [
        (1, "oteryn:item.tibia.i14756".to_owned()),
        (2, "oteryn:item.tibia.i28484".to_owned()),
    ];
    assert_eq!(claims().fetch_all(&h.pool).await?, expected);
    let inventory: Vec<(i16, String, i64)> = sqlx::query_as(
        "SELECT c.category,i.definition_production_key,i.quantity::bigint
         FROM game_cake_reward_claims c JOIN game_reward_claim_mint_receipts r USING(transaction_id)
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_container_entries e USING(item_instance_id)
         WHERE e.character_id=c.character_id ORDER BY c.category",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        inventory,
        expected.map(|(category, key)| (category, key, 1))
    );
    Ok(())
}
