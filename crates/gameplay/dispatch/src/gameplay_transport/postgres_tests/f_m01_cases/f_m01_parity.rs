use super::super::autowalk_fixtures::{COIN, DOOR, at, bundle, pos, read, send};
use super::super::fixture::{Harness, debug, join_two, run};
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::DurabilityRoot;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{MovementFacing, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::map::boot::{BootPins, boot};
use crate::map::facts::ItemDefinition;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::target_move::{
    COMMAND_TYPE_FOLLOW_STATE, COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent,
    encode_target_move_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition,
    decode_step_result_profile, encode_step_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityRef, decode_world_spatial_entities_delta_with_item_handles,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_state_delta, decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[derive(Clone, Copy)]
enum Parity {
    Obstacle,
    Diagonal,
    FollowFloor,
}

#[test]
fn walk_chooses_the_pinned_equal_length_wall_detour() -> TestResult {
    run_case(
        "walk_chooses_the_pinned_equal_length_wall_detour",
        Parity::Obstacle,
    )
}

#[test]
fn diagonal_step_receipt_is_three_cardinal_beats() -> TestResult {
    run_case(
        "diagonal_step_receipt_is_three_cardinal_beats",
        Parity::Diagonal,
    )
}

#[test]
fn follow_clears_attack_before_the_step_and_stops_on_target_floor_exit() -> TestResult {
    run_case(
        "follow_clears_attack_before_the_step_and_stops_on_target_floor_exit",
        Parity::FollowFloor,
    )
}

fn run_case(name: &'static str, case: Parity) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "m01_parity", true, false).await?;
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let world = crate::foundation::WorldId::decode(&super::super::id(42)).map_err(debug)?;
                let channel =
                    crate::foundation::ChannelId::decode(&super::super::id(43)).map_err(debug)?;
                let (controller, pin) =
                    super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                        world,
                        "content-1",
                    )?;
                let active = controller.active().ok_or("active generation")?;
                let native = active.native_gameplay().ok_or("native gameplay")?;
                let index = native.item_index().ok_or("item index")?;
                let reference = |key: &str| {
                    index
                        .definition_ref("Item", key, "definition-r1")
                        .ok_or("bundle item")
                };
                let (bytes, pins) = if matches!(case, Parity::FollowFloor) {
                    // Combat needs the existing fixture's Tibia-keyed ground spell facts.
                    super::super::creature_push_fixtures::bundle(None)?
                } else {
                    bundle(reference(DOOR)?.get() - 1, reference(COIN)?.get() - 1)?
                };
                let base = crate::map::load(&bytes, &pins).map_err(debug)?;
                let map = boot(
                    &bytes,
                    &BootPins {
                        map_revision: crate::map::overlay::map_revision(&base),
                        bundle: pins,
                        start: pos(1, 2),
                    },
                    world,
                    channel,
                    |key| {
                        let item_reference = if matches!(case, Parity::FollowFloor) {
                            // The creature-push bundle includes four unused trap
                            // palette entries with fixture-local references.
                            std::num::NonZeroU32::new(match key {
                                "oteryn:item.tibia.i3944" => 4,
                                "oteryn:item.tibia.i3945" => 5,
                                "oteryn:item.tibia.i12368" => 6,
                                "oteryn:item.tibia.i12369" => 7,
                                _ => return None,
                            })?
                        } else {
                            reference(key).ok()?
                        };
                        Some(ItemDefinition {
                            reference: item_reference,
                            solid: Some(key == DOOR),
                            blocks_projectile: key == DOOR,
                            pickupable: key == COIN,
                            door: key == DOOR,
                        })
                    },
                )
                .map_err(debug)?;
                let room = pin.qualified_room();
                let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
                let frame = map.frame_binding_digest(world);
                sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                    .bind(world.as_bytes().as_slice())
                    .bind(channel.as_bytes().as_slice())
                    .execute(&h.pool)
                    .await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                    .bind(world.as_bytes().as_slice())
                    .bind(channel.as_bytes().as_slice())
                    .bind(active.identity().server_artifact_digest().as_slice())
                    .bind(active.identity().client_artifact_digest().as_slice())
                    .bind(frame.as_slice())
                    .execute(&h.pool)
                    .await?;

                // A movement equipment read requires the owning equipment revision,
                // even when this character enters the scene without equipped items.
                sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
                    .bind(super::super::id(41).as_slice())
                    .execute(&h.pool)
                    .await?;
                let cp = ChannelContentPin::from_activation(
                    world,
                    1,
                    active.identity().server_artifact_digest(),
                    active.identity().client_artifact_digest(),
                    frame,
                    map.map_revision_digest(),
                    (1, 2, 7),
                );
                let mut deps =
                    Dependencies::with_content(cp, room.clone(), native.spell_book().clone())?;
                deps.combat_room = Some(
                    room.bundle_view(
                        cells.clone(),
                        frame,
                        map.map_revision_digest(),
                        crate::content::NativeEntryStart {
                            x: 1,
                            y: 2,
                            floor: 7,
                        },
                    )
                    .ok_or("bundle movement view")?,
                );
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(active);
                owner.test_step_wait_receipts = Some(true);
                owner.movement_cells = (&cells).into();
                deps.initialize(&owner).await;
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[6, 13, 17, 31, 64, 371, 605],
                )
                .ok_or("movement capabilities")?;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session(admitted.game_session_id)
                    .await?;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                {
                    let mut runtime = deps.runtime.lock().await;
                    runtime
                        .initialize_first_entry_position(deps.actor)
                        .map_err(debug)?;
                    runtime
                        .bind_attacker_lease(
                            deps.actor,
                            admitted.game_session_id,
                            current.current_character_lease(),
                        )
                        .map_err(debug)?;
                }
                let (mut server, client) = tokio::io::duplex(1 << 20);
                let (end, result) = join_two(
                    DurabilityRoot::with_holder_owner(serve_admitted(
                        &mut server,
                        admitted,
                        &owner,
                        IDLE_LIVENESS,
                    )),
                    drive(client, &owner, admitted, case),
                )
                .await;
                result?;
                assert!(
                    matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                    "{end:?}"
                );
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

async fn drive(
    mut client: DuplexStream,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Parity,
) -> TestResult {
    loop {
        let frame = read(&mut client).await?;
        if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
            break;
        }
    }
    match case {
        Parity::Obstacle => obstacle(&mut client).await?,
        Parity::Diagonal => diagonal(&mut client).await?,
        Parity::FollowFloor => follow_floor(&mut client, owner, admitted).await?,
    }
    client.shutdown().await?;
    Ok(())
}

async fn obstacle(client: &mut DuplexStream) -> TestResult {
    // Crystal 201189f8 src/map/map.cpp:598-607, 715-726 and
    // src/map/utils/astarnodes.cpp:195-207, 282-284 resolve equal-length
    // routes by node score. The fixture wall at x=3 forces the southern detour.
    target_move(
        client,
        1,
        TargetMoveIntent::Walk(ActorPosition {
            x: 4,
            y: 2,
            floor: 7,
        }),
    )
    .await?;
    assert_eq!(reply(client, 1).await?, [8, 1]);
    let mut previous = at(1, 2);
    for expected in [at(2, 2), at(2, 3), at(3, 3), at(4, 3), at(4, 2)] {
        assert_eq!(next_step(client, previous).await?, expected);
        previous = expected;
    }
    Ok(())
}

async fn diagonal(client: &mut DuplexStream) -> TestResult {
    // Crystal 201189f8 src/creatures/creature.cpp:1492-1504 rounds to the beat
    // before applying WALK_DIAGONAL_EXTRA_COST=3 (src/creatures/creature.hpp:53).
    let mut waits = Vec::new();
    let mut previous = at(1, 2);
    for (id, direction, expected) in [
        (1, StepDirection::East, at(2, 2)),
        (2, StepDirection::SouthWest, at(1, 3)),
    ] {
        send(
            client,
            id,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &encode_step_intent(direction),
        )
        .await?;
        let receipt =
            decode_step_result_profile(&reply(client, id).await?, true, true).map_err(debug)?;
        assert_eq!(receipt.disposition, StepDisposition::Moved);
        assert!(receipt.step_wait_ms > 0);
        assert_eq!(next_step(client, previous).await?, expected);
        previous = expected;
        waits.push(receipt.step_wait_ms);
    }
    assert_eq!(waits[1], 3 * waits[0]);
    Ok(())
}

async fn follow_floor(
    client: &mut DuplexStream,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("follower")?;
    let (rat, reference) = {
        let mut runtime = owner.runtime.lock().await;
        owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or("native rat policies")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let pin = runtime.content_pin().clone();
        let rat = runtime
            .realize_native_qualification_spawn(pin, "oteryn:creature.rat", at(2, 4))
            .map_err(debug)?
            .actor;
        let census = runtime.visible_entities();
        let creature = census
            .creatures
            .iter()
            .find(|creature| creature.actor == rat)
            .ok_or("follow target")?;
        (
            rat,
            EntityRef {
                identity: rat.placement_identity(),
                generation: creature.generation,
            },
        )
    };
    {
        // Establish the prior attack with the combat owner. The follow command
        // still goes over ingress and must clear this exact target.
        let runtime = owner.runtime.lock().await;
        let held = owner.states.attack.lock().await.set_target(
            &runtime,
            owner.rooms().gate_attack_target(),
            actor,
            admitted.game_session_id,
            owner.owner_now(),
            Some(reference),
            1,
        );
        assert_eq!(held, AttackIntentDisposition::Ok);
    }
    assert_eq!(
        owner
            .observe_combat_state(actor, admitted.game_session_id)
            .await
            .ok_or("held attack")?
            .target,
        Some(reference)
    );
    // Crystal 201189f8 src/game/game.cpp:6311-6319 clears attack before
    // scheduling follow. src/creatures/creature.cpp:476-484 ends it on a z change.
    target_move(client, 1, TargetMoveIntent::Follow(reference)).await?;
    assert_eq!(reply(client, 1).await?, [8, 1]);
    assert_eq!(
        owner
            .observe_combat_state(actor, admitted.game_session_id)
            .await
            .ok_or("cleared attack")?
            .target,
        None
    );
    assert_eq!(next_step(client, at(1, 2)).await?, at(1, 3));

    {
        let mut runtime = owner.runtime.lock().await;
        let mut movement = runtime.borrow_movement_position();
        let before = movement.read(rat).map_err(debug)?;
        movement
            .commit_creature_relocation(
                rat,
                before,
                MovementLocalPosition {
                    floor: 8,
                    ..before.position()
                },
            )
            .map_err(debug)?;
    }

    // Poll the live follow projection while the connection and PostgreSQL
    // holder keep running their own deadlines.
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut id = 2;
        let mut probe = tokio::time::interval(Duration::from_millis(100));
        probe.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            probe.tick().await;
            send(client, id, COMMAND_TYPE_FOLLOW_STATE, &[]).await?;
            if reply(client, id).await?.is_empty() {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            id += 1;
        }
    })
    .await
    .map_err(|_| "the follow owner kept the target after it left the floor")??;
    let settled = owner
        .runtime
        .lock()
        .await
        .borrow_movement_position()
        .read(actor)
        .map_err(debug)?;
    assert_eq!(settled.position(), at(1, 3));
    assert_eq!(settled.facing(), Some(MovementFacing::South));
    Ok(())
}

async fn target_move(client: &mut DuplexStream, id: u64, intent: TargetMoveIntent) -> TestResult {
    send(
        client,
        id,
        COMMAND_TYPE_TARGET_MOVE_INTENT,
        &encode_target_move_intent(intent).map_err(debug)?,
    )
    .await
}

async fn reply(client: &mut DuplexStream, id: u64) -> TestResult<Vec<u8>> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, id);
            assert_eq!(
                result.status,
                CommandStatus::Accepted,
                "command {id}, payload {:?}",
                result.payload
            );
            return Ok(result.payload.to_vec());
        }
    }
}

async fn next_step(
    client: &mut DuplexStream,
    previous: MovementLocalPosition,
) -> TestResult<MovementLocalPosition> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id == 1 {
                let spatial = decode_world_spatial_entities_delta_with_item_handles(delta.payload)
                    .map_err(debug)?;
                let at = spatial.actor_position;
                let position = MovementLocalPosition {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                };
                if position != previous {
                    return Ok(position);
                }
            }
        }
    }
}
