use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::tcp_tls::read_frame;
use oteryn_protocol_oteryn::world_map::MapOrigin;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection, StepDisposition};
use oteryn_protocol_oteryn::{
    FoundationProtocolError, MessageType, decode_protocol_error, decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::AsyncReadExt;

#[test]
fn f_uiworldview_bundle_walk_reports_map_origin_and_saves_last_position() -> TestResult {
    exercise(
        Case::Walk,
        "f_uiworldview_bundle_walk_reports_map_origin_and_saves_last_position",
    )
}

#[test]
fn f_uiworldview_selected_map_without_snapshot_owner_disconnects_before_snapshot() -> TestResult {
    exercise(
        Case::MissingOwner,
        "f_uiworldview_selected_map_without_snapshot_owner_disconnects_before_snapshot",
    )
}

#[test]
fn f_uiworldview_duplicate_walk_moves_the_actor_only_once() -> TestResult {
    exercise(
        Case::DuplicateWalk,
        "f_uiworldview_duplicate_walk_moves_the_actor_only_once",
    )
}

#[derive(Clone, Copy)]
enum Case {
    Walk,
    MissingOwner,
    DuplicateWalk,
}

fn exercise(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "f_uiworldview", true, false).await?;
            let admission = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active content")?;
            let ramp =
                super::quest_world_callbacks_fixtures::callback("marapur-north-temple-ramp")?;
            let trigger = ramp.selector.position.ok_or("ramp trigger")?;
            let start = NativeEntryStart {
                x: i32::from(trigger.x) - 2,
                y: i32::from(trigger.y),
                floor: -i16::from(trigger.floor),
            };
            // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:1815-1836:
            // the edges of the same-floor 18 × 14 aware range are inclusive.
            let west_edge = oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: trigger.x - 10,
                y: trigger.y - 6,
                ..trigger
            };
            let entering_edge = oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: trigger.x + 8,
                y: trigger.y + 7,
                ..trigger
            };
            let world = super::quest_world_callbacks_fixtures::world_cells(
                &ramp,
                trigger,
                100,
                1,
                &[],
                &[],
                None,
                &[west_edge, entering_edge],
            )?;
            let room = activated.qualified_room();
            let cells = world.movement_cells(room.movement_cells())?;
            let pin = ChannelContentPin::from_activation(
                world_id,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                activated.frame_binding().digest(),
                world.map_revision_digest(),
                (start.x, start.y, start.floor),
            );
            let mut deps = Dependencies::with_content(
                pin.clone(),
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            deps.combat_room = Some(
                room.bundle_view(
                    cells.clone(),
                    activated.frame_binding().digest(),
                    world.map_revision_digest(),
                    start,
                )
                .ok_or("qualified bundle room")?,
            );
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            super::boss_activity_fixtures::issue_content_and_reset(&h, &pin).await?;
            deps.runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)?;
            deps.initialize(&owner).await;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let fence = super::death_ml_loss_composed_fixtures::current_fence(
                &owner,
                admitted.game_session_id,
            )
            .await?;
            let (current, _) =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?;
            deps.runtime.lock().await.bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )?;
            if matches!(case, Case::Walk) {
                assert!(owner.track_restored(
                    admitted.game_session_id,
                    deps.actor,
                    &AdmissionPosition::FirstLogin,
                    fence,
                ));
            }
            admitted.item_fence = Some(fence.item_fence());
            h.root
                .initialize_admission_equipment(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    pin.server_artifact_digest(),
                    admission.operation(),
                )
                .await
                .map_err(debug)?;
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 18, 21])
                    .ok_or("bundle map and logout selection")?;
            owner.admit_progression_session(&mut admitted).await;
            assert!(h.root.maintain_ready_once().await?);

            let serve = async {
                if matches!(case, Case::Walk) {
                    let start = ActorPosition {
                        x: start.x,
                        y: start.y,
                        floor: start.floor,
                    };
                    let destination = ActorPosition {
                        x: start.x + 1,
                        ..start
                    };
                    super::source_boss_handoff_fixtures::with_step_peer(
                        &owner,
                        admitted,
                        async |mut client| {
                            let initial = client.world_map_snapshot().ok_or("joined map")?;
                            assert_eq!(initial.header.origin, start);
                            let west = ActorPosition {
                                x: start.x - 8,
                                y: start.y - 6,
                                ..start
                            };
                            let east = ActorPosition {
                                x: start.x + 10,
                                y: start.y + 7,
                                ..start
                            };
                            assert!(initial.tiles.iter().any(|tile| tile.position == west));
                            assert!(!initial.tiles.iter().any(|tile| tile.position == east));
                            let step = client.step(StepDirection::East).await?;
                            assert_eq!(step.disposition, StepDisposition::Moved);
                            assert_eq!(
                                step.world_spatial_delta
                                    .ok_or("step position")?
                                    .value
                                    .actor_position,
                                destination,
                            );
                            tokio::time::timeout(Duration::from_secs(5), async {
                                loop {
                                    let map = client.world_map_snapshot().ok_or("walked map")?;
                                    if map.header.origin == destination {
                                        assert!(
                                            !map.tiles.iter().any(|tile| tile.position == west)
                                        );
                                        assert!(map.tiles.iter().any(|tile| tile.position == east));
                                        let tile = map
                                            .tiles
                                            .iter()
                                            .find(|tile| tile.position == destination)
                                            .ok_or("destination ground tile")?;
                                        assert_eq!(tile.ground_speed, 150);
                                        assert_eq!(
                                            tile.items[0].origin,
                                            MapOrigin::BaseOrdinal {
                                                ordinal: 0,
                                                object_revision: 0
                                            }
                                        );
                                        break;
                                    }
                                    client.wait_for_events(Duration::from_secs(3)).await?;
                                }
                                Ok::<_, Box<dyn std::error::Error>>(())
                            })
                            .await??;
                            let logout = client.logout().await?;
                            assert_eq!(
                                logout.status,
                                oteryn_protocol_oteryn::CommandStatus::Accepted
                            );
                            assert_eq!(
                                logout.result,
                                Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
                            );
                            Ok(())
                        },
                    )
                    .await?;
                    let saved: (i32, i32, i16) = sqlx::query_as(
                    "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions WHERE character_id = encode($1, 'hex')::uuid",
                ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
                    assert_eq!(saved, (destination.x, destination.y, destination.floor));
                } else if matches!(case, Case::DuplicateWalk) {
                    use oteryn_protocol_oteryn::world_spatial::{
                        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, decode_step_result,
                        encode_step_intent,
                    };
                    let command_id = admitted.continuity.next_command_id;
                    let revision = admitted.continuity.world_map_revision;
                    tokio::time::timeout(
                        Duration::from_secs(10),
                        super::admitted_wire_fixtures::drive(&owner, &mut admitted, async |peer| {
                            let kind = COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT;
                            let payload = encode_step_intent(StepDirection::East);
                            let original = peer.send(command_id, kind, &payload).await?;
                            assert_eq!(
                                decode_step_result(&original).map_err(debug)?,
                                StepDisposition::Moved
                            );
                            let replay = peer.send(command_id, kind, &payload).await?;
                            assert_eq!(replay, original);
                            Ok(())
                        }),
                    )
                    .await??;
                    assert_eq!(admitted.continuity.next_command_id, command_id + 1);
                    assert!(admitted.continuity.world_map_revision > revision);
                    let position = deps
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position();
                    assert_eq!(
                        (position.x, position.y, position.floor),
                        (start.x + 1, start.y, start.floor)
                    );
                } else {
                    // Simulate a failed read of the selected bundle map's placement owner
                    // in this case's isolated database. The other snapshot owners stay live.
                    sqlx::query("ALTER TABLE game_map_item_mint_receipts RENAME TO unavailable_map_item_mint_receipts")
                    .execute(&h.pool).await?;
                    let (mut server, mut client) = tokio::io::duplex(1 << 16);
                    let serve = async {
                        let end =
                            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                        drop(server);
                        end
                    };
                    let read = async move {
                        let frame = read_frame(&mut client).await?;
                        let refusal = decode_wire_envelope(&frame).map_err(debug)?;
                        assert_eq!(refusal.message_type(), MessageType::ProtocolError);
                        assert_eq!(
                            decode_protocol_error(refusal.payload())
                                .map_err(debug)?
                                .error_code,
                            FoundationProtocolError::SessionJoinUnavailable.code()
                        );
                        let mut trailing = [0];
                        assert_eq!(client.read(&mut trailing).await?, 0);
                        Ok::<_, Box<dyn std::error::Error>>(())
                    };
                    let (end, refused) =
                        tokio::time::timeout(Duration::from_secs(10), join_two(serve, read))
                            .await?;
                    sqlx::query("ALTER TABLE unavailable_map_item_mint_receipts RENAME TO game_map_item_mint_receipts")
                    .execute(&h.pool).await?;
                    refused?;
                    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
                        return Err(format!("expected disconnected session, got {end:?}").into());
                    };
                    assert_eq!(ended.continuity.world_map_revision, 0);
                }

                Ok::<_, Box<dyn std::error::Error>>(())
            };
            tokio::select! {
                result = serve => result?,
                result = maintain_node_readiness(&h.root) => result?,
            }

            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

// The composed test owner has no node loop to service durability holder returns.
async fn maintain_node_readiness(root: &crate::durability::DurabilityRoot) -> TestResult {
    loop {
        super::maintain_ready(root).await?;
        tokio::task::yield_now().await;
    }
}
