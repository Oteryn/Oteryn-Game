//! Record capability 386 across a real kill, its durable corpse stages and retirement.
use super::TestResult;
use super::fixture::{Harness, debug, join_two, run};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use crate::content::{
    CollisionClass, LogicalCell, bosses::activity_template::PinnedActivitySourceRoom,
};
use crate::foundation::{ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS, fresh_capability_selection, serve_admitted,
};
use oteryn_protocol_oteryn as wire;
use std::time::Duration;
use wire::world_spatial_entities::{self as entities, EntityDetail, EntityFields, EntityKind};

#[test]
fn q04_native_object_appearance_changes_and_retires_on_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("q04-native-object", || {
        run(async |admin| {
            super::reset();
            let source = PinnedActivitySourceRoom::Primal;
            let start = MovementLocalPosition {
                x: 33548,
                y: 32752,
                floor: 14,
            };
            let scene = SourceScene::new(source, start)?;
            let deps = scene.dependencies()?;
            let h = Harness::create_with_admission_seed(admin, "q04_native_object", false, false)
                .await?;
            eprintln!("Q04_NATIVE_OBJECT_POSTGRES_STARTED");
            let result = async {
                let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
                super::house_transfer_fixtures::prepare_owned_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut owner = deps.owner(&h, &authority);
                owner.evidence = &evidence.evidence;
                install_scene(&mut owner, &scene, source)?;
                let cells = scene.room.movement_cells();
                let spawn = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .into_iter()
                    .map(|(dx, dy)| MovementLocalPosition {
                        x: start.x + dx,
                        y: start.y + dy,
                        ..start
                    })
                    .find(|at| {
                        cells.index().lookup(
                            cells.scope(),
                            LogicalCell {
                                x: at.x,
                                y: at.y,
                                z: i32::from(at.floor),
                            },
                        ) == Ok(CollisionClass::Walkable)
                    })
                    .ok_or("neighboring source tile")?;
                let native = owner
                    .active_generation
                    .and_then(|active| active.native_gameplay())
                    .ok_or("native definitions")?;
                super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
                let mut admitted = deps.admitted;
                let supported = [
                    4,
                    6,
                    17,
                    18,
                    30,
                    entities::CAPABILITY_NATIVE_OBJECT_APPEARANCE_V1,
                ];
                admitted.continuity.selected_capabilities =
                    fresh_capability_selection(&owner, &supported)
                        .await
                        .ok_or("native object capability selection")?;
                assert!(
                    admitted
                        .continuity
                        .selected_capabilities
                        .contains(entities::CAPABILITY_NATIVE_OBJECT_APPEARANCE_V1)
                );
                prepare_player(&h, &owner, &mut admitted, 1999).await?;
                let target = {
                    let mut runtime = owner.runtime.lock().await;
                    runtime
                        .install_companion_policies(native.policies().clone())
                        .map_err(|error| format!("native companion policies: {error:?}"))?;
                    let creature = runtime
                        .realize_native_qualification_spawn(
                            scene.pin.clone(),
                            "oteryn:creature.sopping_carcass",
                            spawn,
                        )
                        .map_err(|error| format!("native creature placement: {error:?}"))?;
                    // The kill fixture supplies a pre-injured creature with no damage credit.
                    // Production still owns the lethal hit, reward, Item and every deadline.
                    let actor = creature.actor;
                    assert_eq!(
                        runtime
                            .companion_snapshot(actor)
                            .map_err(debug)?
                            .maximum_health,
                        32_700
                    );
                    runtime.set_test_creature_health(actor, 1).map_err(debug)?;
                    assert!(
                        runtime
                            .borrow_combat_death()
                            .current_session_damage_shares(actor)
                            .map_err(debug)?
                            .is_empty()
                    );
                    assert!(!runtime.retains_corpse_projection(actor));
                    actor
                };
                capture_journey(&h, &owner, admitted, target).await
            }
            .await;
            h.cleanup().await?;
            result?;
            eprintln!("Q04_NATIVE_OBJECT_POSTGRES_COMPLETED");
            Ok(())
        })
    })
}

async fn capture_journey(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: ExactActorRef,
) -> TestResult {
    let (mut client, mut server) = tokio::io::duplex(1 << 20);
    let serve = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let drive = async move {
        let mut initial = Vec::new();
        loop {
            let raw = oteryn_session::read_frame(&mut client).await?;
            let done = wire::decode_wire_envelope(&raw)?.message_type()
                == wire::MessageType::SnapshotCommit;
            initial.push(raw);
            if done {
                break;
            }
        }
        let payload = wire::attack::encode_attack_target_intent(Some(&entities::EntityRef {
            identity: target.placement_identity(),
            generation: target.actor_local_generation(),
        }))
        .map_err(debug)?;
        let kind = wire::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT;
        let id = admitted.continuity.next_command_id;
        let generation = admitted.continuity.connection_generation;
        let session = admitted.game_session_id;
        oteryn_session::write_frame(
            &mut client,
            &wire::encode_client_command_for_session(
                generation,
                &wire::ClientCommandValue {
                    command_id: id,
                    command_type: kind,
                    payload: &payload,
                },
                session.as_bytes(),
            )
            .map_err(debug)?,
        )
        .await?;

        let mut pushed = Vec::new();
        loop {
            let raw = oteryn_session::read_frame(&mut client).await?;
            let frame = wire::decode_wire_envelope(&raw)?;
            let done = frame.message_type() == wire::MessageType::CommandResult;
            if done {
                let reply = wire::decode_command_result(frame.payload())?;
                assert_eq!(
                    (reply.command_id, reply.status),
                    (id, wire::CommandStatus::Accepted)
                );
                assert_eq!(
                    wire::attack::decode_attack_intent_result(reply.payload).map_err(debug)?,
                    wire::attack::AttackIntentDisposition::Ok
                );
                eprintln!("Q04_NATIVE_OBJECT_ATTACK_ACCEPTED");
            }
            pushed.push(raw);
            if done {
                break;
            }
        }

        let mut sequence = admitted.continuity.server_sequence;
        let mut entity = None;
        let mut appearances = Vec::new();
        loop {
            let raw = oteryn_session::read_frame(&mut client).await?;
            let frame = wire::decode_wire_envelope(&raw)?;
            sequence = sequence.max(frame.server_sequence());
            let mut removed = false;
            if frame.message_type() == wire::MessageType::LivenessProbe {
                let probe = wire::decode_liveness_probe(frame.payload())?;
                oteryn_session::write_frame(
                    &mut client,
                    &wire::encode_liveness_ack(generation, probe, frame.server_sequence())?,
                )
                .await?;
            }
            if frame.message_type() == wire::MessageType::StateDelta {
                let delta = wire::decode_state_delta(frame.payload())?;
                if delta.domain_id == wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                    let (delta, _) = entities::decode_world_spatial_entities_delta_with_fields(
                        delta.payload,
                        EntityFields::selected(
                            admitted.continuity.selected_capabilities.as_slice(),
                        ),
                    )
                    .map_err(debug)?;
                    for entry in delta
                        .enter
                        .iter()
                        .chain(&delta.update)
                        .filter(|e| e.kind == EntityKind::Corpse)
                    {
                        assert_eq!(*entity.get_or_insert(entry.entity), entry.entity);
                        let EntityDetail::ObjectWithAppearance {
                            item_definition_ref,
                            appearance_id,
                            item_handle: Some(_),
                            ..
                        } = entry.detail
                        else {
                            return Err("native corpse lacks explicit appearance and handle".into());
                        };
                        assert_ne!(item_definition_ref, u32::from(appearance_id.get()));
                        if appearances.last() != Some(&appearance_id.get()) {
                            appearances.push(appearance_id.get());
                            eprintln!("Q04_NATIVE_OBJECT_APPEARANCE id={appearance_id}");
                        }
                    }
                    removed = entity.is_some_and(|key| delta.leave.contains(&key));
                }
            }
            pushed.push(raw);
            if removed {
                break;
            }
        }

        let rows: Vec<(Vec<u8>, Vec<i32>)> = sqlx::query_as(
            "SELECT uuid_send(item_instance_id), game_summer_corpse_chain(loot_table_production_key)
             FROM game_item_mint_receipts WHERE loot_purpose_key='CORPSE_MATERIALIZATION'
             AND draw_ordinal=0 LIMIT 2",
        )
        .fetch_all(&h.pool)
        .await?;
        let [(item, expected)] = rows.as_slice() else {
            return Err("one corpse mint must settle the captured kill".into());
        };
        assert!(expected.len() > 1);
        assert_eq!(
            appearances
                .iter()
                .map(|id| i32::from(*id))
                .collect::<Vec<_>>(),
            *expected
        );
        let retired: bool = sqlx::query_scalar(
            "SELECT i.lifecycle=2 AND NOT EXISTS(SELECT 1 FROM game_item_ground_locations g
              WHERE g.item_instance_id=i.item_instance_id) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid",
        ).bind(item).fetch_one(&h.pool).await?;
        assert!(retired, "wire leave follows durable retirement");
        if let Some(path) = std::env::var_os("Q04_NATIVE_OBJECT_CAPTURE_PATH") {
            use super::staff_fixtures::hex;
            std::fs::write(
                path,
                serde_json::to_vec(&serde_json::json!({
                    "schema":"OTERYN_NATIVE_SCOPE_REPLAY/v1",
                    "character_id":hex(admitted.item_fence.ok_or("admission item fence")?.character_id.as_bytes()),
                    "admission":capture_metadata(admitted),
                    "initial_frames":initial.iter().map(|frame| hex(frame)).collect::<Vec<_>>(),
                    "pushed_frames":pushed.iter().map(|frame| hex(frame)).collect::<Vec<_>>(),
                    "command":{"kind":kind,"payload":hex(&payload)},
                    "appearances":appearances,
                }))?,
            )?;
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let maintain = async {
        let mut cadence = tokio::time::interval(Duration::from_millis(200));
        let kill_deadline = tokio::time::Instant::now() + Duration::from_secs(45);
        let mut has_corpse = false;
        loop {
            cadence.tick().await;
            // The connection runs its real combat and kill settlement phases.
            // Once there is a projected corpse, run the node's item-clock work.
            if !has_corpse {
                let runtime = owner.runtime.lock().await;
                has_corpse = runtime.retains_corpse_projection(target);
                if !has_corpse && tokio::time::Instant::now() >= kill_deadline {
                    return Err(format!(
                        "dispatched attack did not project the corpse: health={:?}",
                        runtime.live_creature_health(target)
                    )
                    .into());
                }
            }
            if has_corpse {
                // A projected corpse can still have a queued durable kill.
                // Settle before scheduling its item clock, as the node does.
                owner.root.maintain_ready_once().await.map_err(debug)?;
                if owner.drain_kill_rewards(admitted.game_session_id).await
                    != crate::gameplay_transport::kill_reward::DrainOutcome::Drained
                {
                    continue;
                }
                crate::durability::DurabilityRoot::with_background_holder(async {
                    owner.drain_source_item_deadlines().await;
                    owner.drain_corpse_deadlines().await;
                })
                .await;
            }
            if owner.root.has_ready_demand() {
                owner.root.maintain_ready_once().await.map_err(debug)?;
            }
        }
    };
    let drive = async {
        tokio::select! { result = drive => result, result = crate::durability::DurabilityRoot::with_holder_owner(maintain) => result }
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(100), join_two(serve, drive)).await?;
    result?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    Ok(())
}

fn capture_metadata(admitted: AdmittedSession) -> serde_json::Value {
    use super::staff_fixtures::hex;
    serde_json::json!({
        "game_session_id":hex(admitted.game_session_id.as_bytes()),
        "world_id":hex(admitted.world_id.as_bytes()),
        "channel_id":hex(admitted.channel_id.as_bytes()),
        "connection_generation":admitted.continuity.connection_generation,
        "current_server_sequence":admitted.continuity.server_sequence,
        "next_command_id":admitted.continuity.next_command_id,
        "schema_revision":crate::gameplay_transport::connection::SERVER_SCHEMA_REVISION,
        "selected_capabilities":admitted.continuity.selected_capabilities.as_slice(),
    })
}

#[path = "q04_native_scene_capture/empty_outfit.rs"]
mod empty_outfit;

#[path = "q04_native_scene_capture/native_cues.rs"]
mod native_cues;
