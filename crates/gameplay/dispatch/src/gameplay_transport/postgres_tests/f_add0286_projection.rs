use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::foundation::{ExactActorRef, MovementFacing, NpcPlacement, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{AdmissionRefusal, FreshAdmissionAuthority};
use crate::gameplay_transport::npc_talk::{NpcTalkBook, NpcTalkEntry};
use crate::gameplay_transport::world_spatial::ChannelEntities;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Case {
    Legacy,
    Hidden,
    Unbound,
    Replacement,
    Walk,
    StalePlayer,
    NameLimit,
    CreatureVariants,
}

#[test]
fn observers_without_286_receive_entities_without_names() -> TestResult {
    run_case(
        Case::Legacy,
        "observers_without_286_receive_entities_without_names",
    )
}

#[test]
fn out_of_range_npc_is_excluded_even_when_its_name_is_unavailable() -> TestResult {
    run_case(
        Case::Hidden,
        "out_of_range_npc_is_excluded_even_when_its_name_is_unavailable",
    )
}

#[test]
fn visible_npc_without_name_authority_rejects_named_observation() -> TestResult {
    run_case(
        Case::Unbound,
        "visible_npc_without_name_authority_rejects_named_observation",
    )
}

#[test]
fn reconnect_after_lost_step_ack_replays_once_and_replaces_the_retired_npc_label() -> TestResult {
    run_case(
        Case::Replacement,
        "reconnect_after_lost_step_ack_replays_once_and_replaces_the_retired_npc_label",
    )
}

#[test]
fn walking_east_reveals_player_creature_and_npc_names_to_the_native_session() -> TestResult {
    run_case(
        Case::Walk,
        "walking_east_reveals_player_creature_and_npc_names_to_the_native_session",
    )
}

#[test]
fn runtime_player_without_current_durable_session_rejects_named_observation() -> TestResult {
    run_case(
        Case::StalePlayer,
        "runtime_player_without_current_durable_session_rejects_named_observation",
    )
}

#[test]
fn maximum_length_npc_name_is_preserved_and_overlong_name_is_rejected() -> TestResult {
    run_case(
        Case::NameLimit,
        "maximum_length_npc_name_is_preserved_and_overlong_name_is_rejected",
    )
}

#[test]
fn rat_and_cave_rat_keep_distinct_catalogue_names_in_live_projection() -> TestResult {
    run_case(
        Case::CreatureVariants,
        "rat_and_cave_rat_keep_distinct_catalogue_names_in_live_projection",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "ADD-0286 projection test panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_add0286", true, false).await?;
        let recovery = if matches!(case, Case::Replacement) {
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(source)
        } else {
            prepare_current_session(&h).await?;
            None
        };
        if matches!(case, Case::Walk) {
            h.seed_appearance_observer().await?;
            super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(&h)
                .await?;
        }
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let movement = matches!(case, Case::Walk | Case::Replacement);
        let (controller, pin) = if movement {
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?
        } else {
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false)
        };
        let active = controller.active().ok_or("active generation")?;
        let (deps, rat) = if movement {
            let deps = bundle_dependencies(&h, &pin).await?;
            let rat = {
                let mut runtime = deps.runtime.lock().await;
                active
                    .native_gameplay()
                    .ok_or("native gameplay")?
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                runtime
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                let start = runtime
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position();
                let pin = runtime.content_pin().clone();
                runtime
                    .realize_native_qualification_spawn(
                        pin,
                        "oteryn:creature.rat",
                        crate::foundation::MovementLocalPosition {
                            x: start.x + 10,
                            ..start
                        },
                    )
                    .map_err(debug)?
                    .actor
            };
            (deps, rat)
        } else {
            super::loop_monster_fixtures::fixture::dependencies(active, &pin)?
        };
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        if movement {
            let room = deps.combat_room.as_ref().ok_or("bundle combat room")?;
            owner.movement_cells = room.movement_cells().into();
        }
        deps.initialize(&owner).await;
        let legacy = SelectedCapabilities::select(owner.offered_capabilities(), &[6])
            .ok_or("legacy spatial projection")?;
        let named = SelectedCapabilities::select(owner.offered_capabilities(), &[6, 286])
            .ok_or("named spatial projection")?;

        const UNKNOWN: &str = "oteryn:npc.f_add0286_unbound";
        const SAM: &str = "oteryn:npc.sam";
        const RASHID: &str = "oteryn:npc.rashid";
        const BOUNDARY: &str = "oteryn:npc.f_add0286_boundary";
        const OVERLONG: &str = "oteryn:npc.f_add0286_overlong";
        // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:9218-9221
        // sends the complete name. Oteryn's UTF-8 projection admits up to 64 bytes.
        let max_name = "é".repeat(32);
        let overlong = format!("{max_name}a");
        let start = owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        let placement = NpcPlacement {
            x: u16::try_from(start.x + 2)?,
            y: u16::try_from(start.y + 1)?,
            floor: -i8::try_from(start.floor.abs())?,
            direction: MovementFacing::South,
        };
        // Current Tibia names: https://tibia.fandom.com/wiki/Sam and
        // https://tibia.fandom.com/wiki/Rashid.
        let names = if movement {
            use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
            let content =
                std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content"));
            let catalogue = NpcDataCatalogue::load(
                content,
                std::ffi::OsStr::new("world"),
                npc_catalogue_preproduction_limits(),
            )
            .map_err(debug)?;
            NpcTalkBook::from_model(&catalogue.service_model_for_project().map_err(debug)?)
        } else {
            NpcTalkBook::default()
                .with(BOUNDARY, NpcTalkEntry::new(&max_name, None))
                .with(OVERLONG, NpcTalkEntry::new(&overlong, None))
        };
        owner.states.chat.install_npc_talk(Arc::new(names));
        match case {
            Case::Legacy => {
                let channel = owner
                    .observe_projected_entities(deps.actor, legacy)
                    .await
                    .map_err(debug)?;
                assert!(
                    channel
                        .entities
                        .iter()
                        .any(|entry| entry.identity == rat.placement_identity())
                );
                assert!(
                    channel
                        .entities
                        .iter()
                        .any(|entry| entry.identity == deps.actor.placement_identity())
                );
                assert!(
                    channel
                        .entities
                        .iter()
                        .all(|entry| entry.display_name.is_none())
                );
            }
            Case::Hidden => {
                // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:1815-1835
                // rejects actors beyond the floor-adjusted viewport.
                let hidden = owner
                    .runtime
                    .lock()
                    .await
                    .place_dynamic_npc(
                        UNKNOWN,
                        NpcPlacement {
                            x: 100,
                            ..placement
                        },
                    )
                    .map_err(debug)?;
                let channel = owner
                    .observe_projected_entities(deps.actor, named)
                    .await
                    .map_err(debug)?;
                assert!(
                    !channel
                        .entities
                        .iter()
                        .any(|entry| entry.identity == hidden.placement_identity())
                );
                // Current Tibia creature name: https://tibia.fandom.com/wiki/Rat.
                assert_name(&channel, rat, "Rat")?;
                assert_name(&channel, deps.actor, "Fixture Hero")?;
            }
            Case::Unbound => {
                let unbound = owner
                    .runtime
                    .lock()
                    .await
                    .place_dynamic_npc(UNKNOWN, placement)
                    .map_err(debug)?;
                let channel = owner
                    .observe_projected_entities(deps.actor, legacy)
                    .await
                    .map_err(debug)?;
                assert!(
                    channel
                        .entities
                        .iter()
                        .any(|entry| entry.identity == unbound.placement_identity()
                            && entry.display_name.is_none())
                );
                assert!(matches!(
                    owner.observe_projected_entities(deps.actor, named).await,
                    Err(AdmissionRefusal::Rejected)
                ));
            }
            Case::StalePlayer => {
                let peer = {
                    let mut runtime = owner.runtime.lock().await;
                    let session =
                        crate::foundation::GameSessionId::decode(&id(51)).map_err(debug)?;
                    let pending = runtime.reserve_fresh_session(session).map_err(debug)?;
                    let peer = runtime.commit_fresh_session(pending).map_err(debug)?;
                    runtime
                        .initialize_pinned_test_position(
                            peer,
                            crate::foundation::MovementLocalPosition {
                                x: 4,
                                y: 11,
                                floor: -7,
                            },
                        )
                        .map_err(debug)?;
                    peer
                };
                let channel = owner
                    .observe_projected_entities(deps.actor, legacy)
                    .await
                    .map_err(debug)?;
                assert!(
                    channel
                        .entities
                        .iter()
                        .any(|entry| entry.identity == peer.placement_identity()
                            && entry.display_name.is_none())
                );
                assert_eq!(
                    owner.observe_projected_entities(deps.actor, named).await,
                    Err(AdmissionRefusal::Rejected)
                );
            }
            Case::CreatureVariants => {
                let cave_rat = super::creature_push_fixtures::spawn(
                    &owner,
                    "oteryn:creature.cave_rat",
                    crate::foundation::MovementLocalPosition {
                        x: 3,
                        y: 12,
                        floor: -7,
                    },
                )
                .await?;
                let channel = owner
                    .observe_projected_entities(deps.actor, named)
                    .await
                    .map_err(debug)?;
                // Current Tibia: https://tibia.fandom.com/wiki/Rat and
                // https://tibia.fandom.com/wiki/Cave_Rat.
                assert_name(&channel, rat, "Rat")?;
                assert_name(&channel, cave_rat, "Cave Rat")?;
            }
            Case::NameLimit => {
                let npc = owner
                    .runtime
                    .lock()
                    .await
                    .place_dynamic_npc(BOUNDARY, placement)
                    .map_err(debug)?;
                let channel = owner
                    .observe_projected_entities(deps.actor, named)
                    .await
                    .map_err(debug)?;
                assert_name(&channel, npc, &max_name)?;
                {
                    let mut runtime = owner.runtime.lock().await;
                    runtime.remove_dynamic_npc(BOUNDARY).map_err(debug)?;
                    runtime
                        .place_dynamic_npc(OVERLONG, placement)
                        .map_err(debug)?;
                }
                assert_eq!(
                    owner.observe_projected_entities(deps.actor, named).await,
                    Err(AdmissionRefusal::Rejected)
                );
            }
            Case::Walk => {
                let entrants = {
                    let mut runtime = owner.runtime.lock().await;
                    let npc = runtime
                        .place_dynamic_npc(
                            SAM,
                            NpcPlacement {
                                x: u16::try_from(start.x + 10)?,
                                ..placement
                            },
                        )
                        .map_err(debug)?;
                    let edge = crate::foundation::MovementLocalPosition {
                        x: start.x + 10,
                        ..start
                    };
                    let peer_session = crate::foundation::GameSessionId::decode(&id(110))?;
                    let pending = runtime.reserve_fresh_session(peer_session).map_err(debug)?;
                    let peer = runtime.commit_fresh_session(pending).map_err(debug)?;
                    runtime
                        .initialize_pinned_test_position(
                            peer,
                            crate::foundation::MovementLocalPosition {
                                y: start.y + 2,
                                ..edge
                            },
                        )
                        .map_err(debug)?;
                    [(npc, "Sam"), (rat, "Rat"), (peer, "Fixture Watcher")]
                };
                assert_walk(&owner, &deps, named, &entrants).await?;
            }
            Case::Replacement => {
                assert_reconnect(&owner, &deps, named, SAM, RASHID, placement).await?;
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn bundle_dependencies(
    h: &Harness,
    pin: &crate::content::NativeEntryContentPin,
) -> TestResult<super::Dependencies> {
    use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
    use crate::map::{
        boot::{BootPins, boot},
        facts::ItemDefinition,
        overlay::TilePos,
    };
    let world = WorldId::decode(&id(42))?;
    let channel = crate::foundation::ChannelId::decode(&id(43))?;
    let (bytes, bundle) = super::creature_push_fixtures::bundle(None)?;
    let base = crate::map::load(&bytes, &bundle).map_err(debug)?;
    let map = boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle,
            start: TilePos {
                x: 2,
                y: 2,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: std::num::NonZeroU32::new(match key {
                    "oteryn:item.tibia.i3944" => 4,
                    "oteryn:item.tibia.i3945" => 5,
                    "oteryn:item.tibia.i12368" => 6,
                    "oteryn:item.tibia.i12369" => 7,
                    _ => return None,
                })?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let room = pin.qualified_room().clone();
    let start = NativeEntryStart {
        x: 2,
        y: 2,
        floor: 7,
    };
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let combat_room = room
        .bundle_view(
            cells,
            pin.frame_binding().digest(),
            map.map_revision_digest(),
            start,
        )
        .ok_or("bundle combat room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    super::tutorial_vitals_fixture::publish_native_activation(h, pin).await?;
    let mut deps = super::Dependencies::with_content_and_capacity(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    deps.combat_room = Some(combat_room);
    Ok(deps)
}

fn assert_name(channel: &ChannelEntities, actor: ExactActorRef, expected: &str) -> TestResult {
    let entity = channel
        .entities
        .iter()
        .find(|entry| {
            entry.identity == actor.placement_identity()
                && entry.generation == actor.actor_local_generation()
        })
        .ok_or("expected actor generation in projection")?;
    assert_eq!(
        entity
            .display_name
            .as_ref()
            .map(|name| name.as_str())
            .transpose()
            .map_err(debug)?,
        Some(expected)
    );
    Ok(())
}

async fn assert_walk(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    deps: &super::Dependencies,
    selected: SelectedCapabilities,
    entrants: &[(ExactActorRef, &str)],
) -> TestResult {
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_dev_client::native_session as client;
    use oteryn_protocol_oteryn::{
        CharacterId, MessageType, ServerAcceptedValue, decode_wire_envelope,
        encode_server_accepted,
        world_spatial::{StepDirection, StepDisposition},
        world_spatial_entities::EntityRef,
    };
    use std::time::Duration;

    let admitted = positioned_admission(owner, deps, selected).await?;

    let (stream, mut server) = tokio::io::duplex(256 * 1024);
    let serving = async {
        let bytes = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&bytes)?.message_type(),
            MessageType::ClientBootstrap
        );
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: selected.as_slice(),
        })?;
        write_frame(&mut server, &accepted).await?;
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
        )
    };
    let driving = async {
        let mut session = client::Session::admit(
            stream,
            client::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&id(41))?,
                admission_material: b"committed fixture admission",
                client_build_id: "add-0286-names",
                supported_capabilities: selected.as_slice(),
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        let entity_ref = |actor: ExactActorRef| EntityRef {
            identity: actor.placement_identity(),
            generation: actor.actor_local_generation(),
        };
        let joined = session.world_entities().ok_or("joined spatial entities")?;
        let hero = joined
            .get(&entity_ref(deps.actor))
            .and_then(|entry| entry.display_name)
            .ok_or("joined player name")?;
        assert_eq!(hero.as_str().map_err(debug)?, "Fixture Hero");
        for &(actor, name) in entrants {
            assert!(
                joined.get(&entity_ref(actor)).is_none(),
                "{name} visible before stepping"
            );
        }
        assert_eq!(
            session.step(StepDirection::East).await?.disposition,
            StepDisposition::Moved
        );
        let updated = session.world_entities().ok_or("walked spatial entities")?;
        for &(actor, name) in entrants {
            let observed = updated
                .get(&entity_ref(actor))
                .and_then(|entry| entry.display_name)
                .ok_or_else(|| format!("{name} absent after east step"))?;
            assert_eq!(observed.as_str().map_err(debug)?, name);
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, ()) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn assert_reconnect(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    deps: &super::Dependencies,
    selected: SelectedCapabilities,
    retired: &str,
    successor: &str,
    cell: NpcPlacement,
) -> TestResult {
    use crate::gameplay_transport::connection::ControlLossResult;
    use oteryn_protocol_oteryn::CommandStatus;
    use std::time::Duration;
    let first = owner
        .runtime
        .lock()
        .await
        .place_dynamic_npc(retired, cell)
        .map_err(debug)?;
    let channel = owner
        .observe_projected_entities(deps.actor, selected)
        .await
        .map_err(debug)?;
    assert_name(&channel, first, "Sam")?;

    let admitted = positioned_admission(owner, deps, selected).await?;
    let command = admitted.continuity.next_command_id;
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(deps.actor)
        .map_err(debug)?
        .position();
    let (admitted, initial) =
        serve_east_with_unapplied_result(owner, admitted, command, CommandStatus::Accepted).await?;
    assert!(initial.iter().any(|entry| {
        entry.entity.identity == first.placement_identity()
            && entry
                .display_name
                .as_ref()
                .and_then(|name| name.as_str().ok())
                == Some("Sam")
    }));
    assert_eq!(admitted.continuity.next_command_id, command + 1);
    assert_eq!(
        owner.lose_control(admitted, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let replacement = {
        let mut runtime = owner.runtime.lock().await;
        runtime.remove_dynamic_npc(retired).map_err(debug)?;
        runtime.place_dynamic_npc(successor, cell).map_err(debug)?
    };
    assert_eq!(first.actor_local_id(), replacement.actor_local_id());
    assert_ne!(
        first.actor_local_generation(),
        replacement.actor_local_generation()
    );
    let token = super::house_transfer_fixtures::RecoverySource::token(83)?;
    let resumed = super::house_transfer_fixtures::resume_same_session(
        owner,
        admitted.game_session_id,
        &token,
        83,
        selected.as_slice(),
    )
    .await?;
    assert_eq!(resumed.runtime_actor, Some(deps.actor));
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    let (after_replay, entities) =
        serve_east_with_unapplied_result(owner, resumed, command, CommandStatus::DuplicateReplay)
            .await?;
    assert_eq!(after_replay.continuity.next_command_id, command + 1);
    let after = owner
        .runtime
        .lock()
        .await
        .read_actor_position(deps.actor)
        .map_err(debug)?
        .position();
    assert_eq!(
        after,
        crate::foundation::MovementLocalPosition {
            x: before.x + 1,
            ..before
        }
    );
    assert!(
        !entities
            .iter()
            .any(|entry| entry.entity.identity == first.placement_identity())
    );
    let current = entities
        .iter()
        .find(|entry| entry.entity.identity == replacement.placement_identity())
        .ok_or("replacement NPC in reconnect snapshot")?;
    assert_eq!(
        current.entity.generation,
        replacement.actor_local_generation()
    );
    assert_eq!(
        current
            .display_name
            .ok_or("replacement name")?
            .as_str()
            .map_err(debug)?,
        "Rashid"
    );
    Ok(())
}

// Drain the emitted reply at the transport boundary and close without applying or
// acknowledging it. The reconnect fixture advertises last-applied sequence zero.
async fn serve_east_with_unapplied_result(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    command_id: u64,
    expected: oteryn_protocol_oteryn::CommandStatus,
) -> TestResult<(
    crate::gameplay_transport::connection::AdmittedSession,
    Vec<oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntity>,
)> {
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_command_result, decode_snapshot_chunk,
        decode_wire_envelope, encode_client_command,
        world_spatial::{
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition,
            decode_step_result, encode_step_intent,
        },
        world_spatial_entities::{
            EntityFields, decode_world_spatial_entities_snapshot_with_fields,
        },
    };
    let fields = EntityFields::selected(admitted.continuity.selected_capabilities.as_slice());
    let (mut server, mut client) = tokio::io::duplex(256 * 1024);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async move {
        let mut entities = Vec::new();
        loop {
            let bytes = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                        if domain.domain_id == 1 {
                            let (snapshot, _) = decode_world_spatial_entities_snapshot_with_fields(
                                domain.payload,
                                fields,
                            )
                            .map_err(debug)?;
                            entities.extend(snapshot.entities);
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let step = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &encode_step_intent(StepDirection::East),
            },
        )?;
        write_frame(&mut client, &step).await?;
        loop {
            let bytes = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!(reply.command_id, command_id);
                assert_eq!(reply.status, expected);
                assert_eq!(
                    decode_step_result(reply.payload).map_err(debug)?,
                    StepDisposition::Moved
                );
                return Ok::<_, Box<dyn std::error::Error>>(entities);
            }
        }
    };
    let (end, entities) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        tokio::join!(serving, driving)
    })
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
        return Err(format!("step transport ended with {end:?}").into());
    };
    Ok((current, entities?))
}

async fn positioned_admission(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    deps: &super::Dependencies,
    selected: SelectedCapabilities,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    use crate::gameplay_transport::connection::FirstEntryOutcome;
    let mut admitted = deps.admitted;
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(owner.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.controller.as_mut().ok_or("controller")?.transport =
        current.current_transport().ok_or("transport")?;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = selected;
    owner.states.command_ingress.admit(admitted.game_session_id);
    Ok(admitted)
}
