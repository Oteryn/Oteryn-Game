use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelId, WorldId};
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::item_move::{ItemMoveStep, item_move, observe_inventory};
use crate::gameplay_transport::item_view::{ItemKey, ItemViewContinuity, SessionItemView};
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_protocol_oteryn::item_view::{
    EquipmentSlot, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection,
    WorldTilePosition, encode_item_move_intent_for,
};

const SELECTION: ItemMoveSelection = ItemMoveSelection {
    equip_drop: true,
    container_tree: true,
    world_interaction: true,
    manual_sort: true,
};

#[test]
fn equipped_item_drag_into_selected_container_is_atomic_and_replays() -> TestResult {
    run_drag(false)
}

#[test]
fn equipped_item_drag_onto_selected_ground_is_atomic_and_replays() -> TestResult {
    run_drag(true)
}

fn run_drag(ground: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("equipped-item-drag", move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "equipped_item_drag", true, false)
                .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let channel = ChannelId::decode(&id(43)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let active = controller.active().ok_or("active content")?;
            let room = pin.qualified_room().clone();
            let (bytes, pins) = teleport_bundle();
            let map =
                crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
                    .map_err(debug)?;
            let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
            // Use the protection-zone tile from the shared map fixture. The ring's
            // one-shot equip damage is suppressed there and is unrelated to the drag.
            let start = (5, 1, 8);
            let frame = map.frame_binding_digest(world);
            let channel_pin = ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                active.identity().server_artifact_digest(),
                active.identity().client_artifact_digest(),
                frame,
                map.map_revision_digest(),
                start,
            );
            let deps = Dependencies::with_content(
                channel_pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            owner.movement_cells = (&cells).into();
            let session = deps.admitted.game_session_id;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let fence =
                super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
            deps.bind_lease(fence.item_fence()).await?;
            {
                let runtime = owner.runtime.lock().await;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .initialize(
                        &runtime,
                        deps.actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            level: 100,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now(),
                    )
                    .ok_or("spell state")?;
            }
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            let updated = sqlx::query("UPDATE game_character_progression_state SET level=100 WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).execute(&mut *tx).await?;
            assert_eq!(updated.rows_affected(), 1);
            tx.commit().await?;
            item_look_fixtures::seed_main_backpack(
                &h,
                &[
                    ("oteryn:item.tibia.i9393", 1),
                    ("oteryn:item.tibia.i2854", 1),
                    ("oteryn:item.tibia.i3031", 1),
                ],
            )
            .await?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
                .execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
                .bind(active.identity().server_artifact_digest().as_slice())
                .bind(active.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;

            let mut view = SessionItemView::resume(ItemViewContinuity::default())
                .with_equip_drop()
                .with_container_tree();
            let inventory = observe_inventory(&owner, deps.actor, session, &view)
                .await
                .ok_or("inventory")?;
            view.snapshot(inventory, None).map_err(debug)?;
            let item = ItemKey::Instance(id(71));
            let source = view.table().handle(&item).ok_or("ring handle")?;
            let bag = view
                .table()
                .handle(&ItemKey::Instance(id(72)))
                .ok_or("bag handle")?;
            let coin = view
                .table()
                .handle(&ItemKey::Instance(id(73)))
                .ok_or("coin handle")?;
            let command = |command_id| UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence.item_fence()),
            };
            let encode = |destination| {
                encode_item_move_intent_for(
                    &ItemMoveIntent {
                        source,
                        destination,
                    },
                    SELECTION,
                )
                .map_err(debug)
            };
            let equip = encode(ItemMoveDestination::Equipment(EquipmentSlot::Ring))?;
            let equipped = item_move(
                &owner,
                deps.actor,
                command(1),
                &equip,
                SELECTION,
                false,
                &mut view,
            )
            .await;
            assert!(
                matches!(equipped, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
                "{equipped:?}"
            );
            assert_eq!(view.equipped_slot(&item), Some(EquipmentSlot::Ring));

            let tile = WorldTilePosition {
                x: start.0.into(),
                y: start.1.into(),
                floor: start.2.into(),
            };
            let (invalid, refused, destination) = if ground {
                (
                    ItemMoveDestination::Ground(WorldTilePosition {
                        x: tile.x + 10,
                        ..tile
                    }),
                    ItemMoveOutcome::TooFar,
                    ItemMoveDestination::Ground(tile),
                )
            } else {
                (
                    ItemMoveDestination::Container(coin, None),
                    ItemMoveOutcome::NotSupported,
                    ItemMoveDestination::Container(bag, Some(1)),
                )
            };
            eprintln!("POSTGRES_STARTED equipped item drag");
            let result = item_move(
                &owner,
                deps.actor,
                command(2),
                &encode(invalid)?,
                SELECTION,
                false,
                &mut view,
            )
            .await;
            assert_eq!(result, ItemMoveStep::Result(refused, Vec::new()));
            assert_eq!(custody(&h).await?, (true, false, false, "2".to_owned(), 0));

            let drag = encode(destination)?;
            for _ in 0..2 {
                let result = item_move(
                    &owner,
                    deps.actor,
                    command(3),
                    &drag,
                    SELECTION,
                    false,
                    &mut view,
                )
                .await;
                assert!(
                    matches!(result, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
                    "{result:?}"
                );
                assert_eq!(view.equipped_slot(&item), None);
                assert_eq!(
                    custody(&h).await?,
                    (false, !ground, ground, "3".to_owned(), 1)
                );
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn custody(h: &Harness) -> TestResult<(bool, bool, bool, String, i64)> {
    Ok(sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid), \
                EXISTS(SELECT 1 FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid), \
                EXISTS(SELECT 1 FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid AND spatial_position=$4), \
                (SELECT revision::text FROM game_character_equipment_state WHERE character_id=encode($3,'hex')::uuid), \
                (SELECT count(*) FROM game_item_loop_move_lines WHERE item_instance_id=encode($1,'hex')::uuid)",
    )
    .bind(id(71).as_slice()).bind(id(72).as_slice()).bind(id(41).as_slice())
    .bind([5_i32.to_be_bytes().as_slice(), &1_i32.to_be_bytes(), &(-8_i16).to_be_bytes()].concat())
    .fetch_one(&h.pool).await?)
}
