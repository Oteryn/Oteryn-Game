//! Swamp Fever's save-scoped opening and Medicine Pouch collection.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use oteryn_gameplay_quests::quest::{
    authored_bindings::Trigger,
    loader::load_embedded_quest_state,
    world_callbacks::{self, Offering, Position},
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
            let placement =
                super::npc_placement_fixtures::published(NPC)?.ok_or("Ottokar placement")?;
            let cell = &placement["cell"];
            let position = Position {
                x: u16::try_from(cell["x"].as_u64().ok_or("placement x")?)?,
                y: u16::try_from(cell["y"].as_u64().ok_or("placement y")?)?,
                floor: -i8::try_from(cell["floor"].as_u64().ok_or("placement floor")?)?,
            };
            let start = Position {
                x: position.x.checked_sub(1).ok_or("Ottokar approach x")?,
                ..position
            };
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) = activated_with_loot_tables(world, None);
            let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
            let geometry = world_callbacks::load()?
                .into_iter()
                .find(|callback| callback.key.ends_with("behemoth"))
                .ok_or("bundle geometry seed")?;
            let bundle = super::quest_world_callbacks_fixtures::world(&geometry, start)?;
            let cells = bundle
                .movement_cells(room.movement_cells())
                .map_err(debug)?;
            let channel_pin = ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                bundle.map_revision_digest(),
                (
                    i32::from(start.x),
                    i32::from(start.y),
                    -i16::from(start.floor),
                ),
            );
            let deps = Dependencies::with_content(
                channel_pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = controller.active();
            owner.movement_cells = (&cells).into();
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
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
            super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
            let mut pickup = Offering {
                position,
                item: pouches.item.clone(),
                count: pouches.count - 1,
            };
            let first = pickup_without_observer(&owner, &admitted, &pickup, 8001).await?;
            replay_pickup(&owner, &admitted, first).await?;
            assert_eq!(
                collection_receipts().await?,
                0,
                "collection requires the current-save opening"
            );

            super::classic_quests_fixtures::talk(&mut owner, &admitted, ottokar, 8002, "hi")
                .await?;
            let reply = super::classic_quests_fixtures::talk(
                &mut owner,
                &admitted,
                ottokar,
                8003,
                "swamp fever",
            )
            .await?;
            assert!(reply.iter().any(|line| line.contains("medicine pouches")));
            replay_pickup(&owner, &admitted, first).await?;
            assert_eq!(
                collection_receipts().await?,
                0,
                "a short batch cannot advance"
            );

            pickup.count = 1;
            let (pending_stream, reference) = {
                use oteryn_protocol_oteryn::item_view as items;
                let wire = items::encode_item_move_intent(&items::ItemMoveIntent {
                    source: std::num::NonZeroU64::MIN,
                    destination: items::ItemMoveDestination::MainBackpack,
                })
                .map_err(debug)?;
                super::item_mutation_receipt::reserve(&owner, &admitted, &wire)?
            };
            owner.mark_item_mutation(
                reference,
                crate::gameplay_transport::session_ingress::ItemMutationReceipt::Move,
            );
            let fifth = {
                let fence = owner
                    .current_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(debug)?
                    .ok_or("quest fence")?
                    .item_fence();
                let command = UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: reference.command_id().get(),
                    item_fence: Some(fence),
                };
                // The transfer's own transaction decides the owed row under the Collect probe.
                crate::durability::quest_state::collect_outcome::with_collect_probe(
                    crate::gameplay_transport::quest_collections::collect_probe(&owner, &command),
                    super::quest_world_callbacks_fixtures::input_item_with_transfer_ordinal(
                        &owner,
                        fence,
                        &pickup,
                        8005,
                        true,
                        command.command_id,
                    ),
                )
                .await?;
                command
            };
            // Hold the owed row, so the composed tail cannot settle it for this acknowledgement.
            let mut held = h.pool.begin().await?;
            let owed: i16 = sqlx::query_scalar(
                "SELECT state FROM game_quest_collect_outcome
                 WHERE command_id=$1::text::numeric AND transition_key=$2 FOR UPDATE",
            )
            .bind(fifth.command_id.to_string())
            .bind(&collection.key)
            .fetch_one(&mut *held)
            .await?;
            assert_eq!(owed, 1, "the fifth pickup decided an owed row");
            let deferred = owner.committed_item_move(deps.actor, fifth).await;
            held.rollback().await?;
            assert!(
                matches!(
                    deferred,
                    Err(
                        crate::durability::item_transfer::ItemTransferError::Unavailable(
                            crate::durability::DurabilityError::CommitOutcomeUnknown
                        )
                    )
                ),
                "a committed pickup cannot be acknowledged until collection can observe it"
            );
            drop(pending_stream);
            assert_eq!(
                collection_receipts().await?,
                0,
                "pickup acknowledgement was lost"
            );
            let mut lost = admitted;
            lost.item_fence = fifth.item_fence;
            let (_, payload) =
                super::item_mutation_receipt::recover(&owner, lost, reference).await?;
            let result = oteryn_protocol_oteryn::item_view::decode_item_move_result(&payload)
                .map_err(debug)?;
            assert_eq!(
                result,
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved
            );
            assert_eq!(
                collection_receipts().await?,
                1,
                "receipt recovery observes the fifth pouch before restoring the stream"
            );
            replay_pickup(&owner, &admitted, fifth).await?;
            assert_eq!(collection_receipts().await?, 1, "replay remains idempotent");
            let carried: i64 = sqlx::query_scalar(
                "SELECT coalesce(sum(i.quantity), 0)::bigint FROM game_item_container_entries e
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
            pickup.item = "oteryn:item.tibia.i3035".into();
            let next_save = pickup_without_observer(&owner, &admitted, &pickup, 8007).await?;
            replay_pickup(&owner, &admitted, next_save).await?;
            assert_eq!(
                collection_receipts().await?,
                1,
                "the next save requires a fresh opening"
            );
            super::classic_quests_fixtures::talk(
                &mut owner,
                &admitted,
                ottokar,
                8008,
                "swamp fever",
            )
            .await?;
            let next_open = pickup_without_observer(&owner, &admitted, &pickup, 8009).await?;
            replay_pickup(&owner, &admitted, next_open).await?;
            assert_eq!(collection_receipts().await?, 2);

            drop(seal);
            h.cleanup().await
        })
    })
}

async fn pickup_without_observer(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
    item: &Offering,
    seed: u64,
) -> TestResult<UseCommand> {
    use super::quest_world_callbacks_fixtures::{input_item, input_item_transfer_ordinal};

    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?
        .item_fence();
    let command = UseCommand {
        game_session_id: session,
        command_id: input_item_transfer_ordinal(seed),
        item_fence: Some(fence),
    };
    // Commit at the durable owner without reaching the composed acknowledgement. As on a
    // connection, the transfer's own transaction decides any owed Collect row.
    crate::durability::quest_state::collect_outcome::with_collect_probe(
        crate::gameplay_transport::quest_collections::collect_probe(owner, &command),
        input_item(owner, fence, item, seed, true),
    )
    .await?;
    Ok(command)
}

async fn replay_pickup(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
    command: UseCommand,
) -> TestResult {
    let receipt = owner
        .committed_item_move(admitted.runtime_actor.ok_or("actor")?, command)
        .await
        .map_err(debug)?;
    assert!(
        receipt.is_some(),
        "replay must prove the original pickup committed"
    );
    Ok(())
}
