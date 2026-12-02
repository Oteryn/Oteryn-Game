//! Swamp Fever's save-scoped opening and Medicine Pouch collection.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{ChannelContentPin, MovementLocalPosition, WorldId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, UseCommand};
use oteryn_gameplay_quests::quest::{
    authored_bindings::Trigger, loader::load_embedded_quest_state,
};
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.swamp_fever_world_change";
const NPC: &str = "oteryn:npc.ottokar";

#[test]
fn r4_d07_swamp_fever_collection_is_scoped_to_ottokars_current_save() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("r4-d07-swamp-fever", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "r4_d07_swamp_fever", true, false)
                .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) = activated_with_loot_tables(world, None);
            let channel_pin = ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                pin.qualified_room().map_revision_digest(),
                (2, 0, 7),
            );
            let deps = Dependencies::with_content(
                channel_pin,
                crate::content::qualify_native_entry_room(world).map_err(debug)?,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = controller.active();
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
            let catalogue = loaded.catalogue();
            let binding = catalogue
                .authored_bindings()
                .ok_or("bindings")?
                .quests
                .iter()
                .find(|binding| binding.quest == QUEST)
                .ok_or("Swamp Fever binding")?;
            let [stage] = binding.stages.as_slice() else {
                return Err("expected the Medicine Pouch collection slice".into());
            };
            let Trigger::Collect { collection } = &stage.trigger else {
                return Err("expected a native collection stage".into());
            };
            let [pouches] = collection.items.as_slice() else {
                return Err("expected one Medicine Pouch identity".into());
            };
            owner.quest_catalogue = Some(Arc::new(catalogue.clone()));
            deps.initialize(&owner).await;
            for epoch in [1_i64, 2] {
                sqlx::query(
                    "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                     VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')",
                ).bind(owner.world_id.as_bytes().as_slice()).bind(epoch).bind([7_u8; 32].as_slice())
                    .execute(&h.pool).await?;
                sqlx::query(
                    "INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys)
                     VALUES(encode($1,'hex')::uuid,$2,false,'',1,'{}')",
                ).bind(owner.world_id.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
            }
            sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
                .bind(owner.world_id.as_bytes().as_slice())
                .execute(&h.pool)
                .await?;

            let placement =
                super::npc_placement_fixtures::published(NPC)?.ok_or("Ottokar placement")?;
            let cell = &placement["cell"];
            let position = oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: u16::try_from(cell["x"].as_u64().ok_or("placement x")?)?,
                y: u16::try_from(cell["y"].as_u64().ok_or("placement y")?)?,
                floor: -i8::try_from(cell["floor"].as_u64().ok_or("placement floor")?)?,
            };
            owner
                .runtime
                .lock()
                .await
                .initialize_pinned_test_position(
                    deps.actor,
                    MovementLocalPosition {
                        x: i32::from(position.x) - 1,
                        y: i32::from(position.y),
                        floor: i16::from(position.floor),
                    },
                )
                .map_err(debug)?;
            owner.admit_quest_session(&admitted).await;
            let [ottokar] = super::classic_quests_fixtures::install_positions(
                &owner,
                &admitted,
                [NPC],
                [position],
            )
            .await?;

            let collection_receipts = || async {
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_character_event_quest_progress
                     WHERE quest_key=$1 AND transition_key=$2",
                )
                .bind(QUEST)
                .bind(&collection.key)
                .fetch_one(&h.pool)
                .await
            };
            add_pouches(&h, &pouches.item, 1, pouches.count - 1).await?;
            observe_collection(&owner, &admitted, 8001).await?;
            assert_eq!(
                collection_receipts().await?,
                0,
                "collection requires the current-save opening"
            );

            super::classic_quests_fixtures::talk(&mut owner, &mut admitted, ottokar, 8002, "hi")
                .await?;
            let reply = super::classic_quests_fixtures::talk(
                &mut owner,
                &mut admitted,
                ottokar,
                8003,
                "swamp fever",
            )
            .await?;
            assert!(reply.iter().any(|line| line.contains("medicine pouches")));
            observe_collection(&owner, &admitted, 8004).await?;
            assert_eq!(
                collection_receipts().await?,
                0,
                "a short batch cannot advance"
            );

            add_pouches(&h, &pouches.item, pouches.count, pouches.count).await?;
            for ordinal in [8005, 8005, 8006] {
                observe_collection(&owner, &admitted, ordinal).await?;
            }
            assert_eq!(collection_receipts().await?, 1);
            let carried: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_container_entries e
                 JOIN game_item_instances i USING(item_instance_id)
                 WHERE i.definition_production_key=$1 AND i.lifecycle=1",
            )
            .bind(&pouches.item)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                carried,
                i64::from(pouches.count),
                "collection preserves custody"
            );

            sqlx::query("UPDATE game_world_reset_active SET reset_epoch=2 WHERE world_id=encode($1,'hex')::uuid")
                .bind(owner.world_id.as_bytes().as_slice()).execute(&h.pool).await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            observe_collection(&owner, &admitted, 8007).await?;
            assert_eq!(
                collection_receipts().await?,
                1,
                "the next save requires a fresh opening"
            );
            super::classic_quests_fixtures::talk(
                &mut owner,
                &mut admitted,
                ottokar,
                8008,
                "swamp fever",
            )
            .await?;
            observe_collection(&owner, &admitted, 8009).await?;
            assert_eq!(collection_receipts().await?, 2);

            drop(seal);
            h.cleanup().await
        })
    })
}

async fn observe_collection(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
    command_id: u64,
) -> TestResult {
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?;
    crate::gameplay_transport::quest_collections::after_move(
        owner,
        admitted.runtime_actor.ok_or("actor")?,
        UseCommand {
            game_session_id: session,
            command_id,
            item_fence: Some(fence.item_fence()),
        },
    )
    .await;
    Ok(())
}

async fn add_pouches(h: &Harness, item: &str, start: u16, count: u16) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    if start == 1 {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(
                200,
                "oteryn:item.tibia.i2854",
                "definition-r1",
                1,
            ),
        ))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(200).as_slice()).bind(id(42).as_slice()).bind(id(245).as_slice())
            .execute(&mut *tx).await?;
    }
    for ordinal in start..=count {
        let seed = 200 + u8::try_from(ordinal)?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(seed, item, "definition-r1", 1),
        ))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::bigint,encode($6,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(200).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice())
            .bind(i64::from(ordinal)).bind(id(246).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
