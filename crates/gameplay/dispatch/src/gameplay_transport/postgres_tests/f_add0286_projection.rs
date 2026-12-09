use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::foundation::{ExactActorRef, MovementFacing, NpcPlacement, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{AdmissionRefusal, FreshAdmissionAuthority};
use crate::gameplay_transport::npc_talk::{NpcTalkBook, NpcTalkEntry};
use crate::gameplay_transport::world_spatial::ChannelEntities;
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
fn reconnect_snapshot_drops_retired_npc_and_names_its_replacement() -> TestResult {
    run_case(
        Case::Replacement,
        "reconnect_snapshot_drops_retired_npc_and_names_its_replacement",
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
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let active = controller.active().ok_or("active generation")?;
        let (deps, rat) = super::loop_monster_fixtures::fixture::dependencies(active, &pin)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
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
        let placement = NpcPlacement {
            x: 4,
            y: 12,
            floor: -7,
            direction: MovementFacing::South,
        };
        // Current Tibia names: https://tibia.fandom.com/wiki/Sam and
        // https://tibia.fandom.com/wiki/Rashid.
        owner.states.chat.install_npc_talk(Arc::new(
            NpcTalkBook::default()
                .with(SAM, NpcTalkEntry::new("Sam", None))
                .with(RASHID, NpcTalkEntry::new("Rashid", None))
                .with(BOUNDARY, NpcTalkEntry::new(&max_name, None))
                .with(OVERLONG, NpcTalkEntry::new(&overlong, None)),
        ));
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
                        .place_dynamic_npc(SAM, NpcPlacement { x: 12, ..placement })
                        .map_err(debug)?;
                    let edge = crate::foundation::MovementLocalPosition {
                        x: 12,
                        y: 11,
                        floor: -7,
                    };
                    crate::movement::relocate::relocate_creature(
                        &mut runtime,
                        rat,
                        deps.room.movement_cells(),
                        &std::collections::BTreeSet::new(),
                        edge,
                    )
                    .map_err(debug)?;
                    let peer_session = crate::foundation::GameSessionId::decode(&id(110))?;
                    let pending = runtime.reserve_fresh_session(peer_session).map_err(debug)?;
                    let peer = runtime.commit_fresh_session(pending).map_err(debug)?;
                    runtime
                        .initialize_pinned_test_position(
                            peer,
                            crate::foundation::MovementLocalPosition { y: 13, ..edge },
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
    use oteryn_protocol_oteryn::{
        MessageType, decode_snapshot_chunk, decode_wire_envelope,
        world_spatial_entities::{
            EntityFields, decode_world_spatial_entities_snapshot_with_fields,
        },
    };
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
    let (_, output) =
        super::weather_wire_fixtures::fixture_access::serve_input(owner, resumed, &[]).await?;
    let mut stream = output.as_slice();
    let mut entities = Vec::new();
    while !stream.is_empty() {
        let bytes = crate::gameplay_transport::tcp_tls::read_frame(&mut stream).await?;
        let envelope = decode_wire_envelope(&bytes)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                if domain.domain_id == 1 {
                    let (snapshot, _) = decode_world_spatial_entities_snapshot_with_fields(
                        domain.payload,
                        EntityFields::selected(selected.as_slice()),
                    )
                    .map_err(debug)?;
                    entities.extend(snapshot.entities);
                }
            }
        }
    }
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
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.controller.as_mut().ok_or("controller")?.transport =
        current.current_transport().ok_or("transport")?;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = selected;
    owner.states.command_ingress.admit(admitted.game_session_id);
    Ok(admitted)
}
