use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{self as wire, npc_service as npc, world_spatial_entities as spatial};
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn entity(kind: spatial::EntityKind, marker: u8, x: i32) -> spatial::WorldSpatialEntity {
    spatial::WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind,
        entity: spatial::EntityRef {
            identity: id(marker),
            generation: 1,
        },
        position: wire::world_spatial::ActorPosition {
            x,
            y: 200,
            floor: 0,
        },
        detail: spatial::EntityDetail::Actor {
            direction: wire::world_spatial::StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

#[test]
fn f_w05c_rotation_retires_the_visible_npc_and_targets_the_replacement() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(10), replay_rotation()).await?
                })
        })?
        .join()
        .map_err(|_| "rotation replay thread panicked")?
}

async fn replay_rotation() -> TestResult {
    let player = entity(spatial::EntityKind::Player, 1, 100);
    let old = entity(spatial::EntityKind::Npc, 2, 101);
    let replacement = entity(spatial::EntityKind::Npc, 3, 102);
    let old_tile = TileCoord::new(101, 200);
    let new_tile = TileCoord::new(102, 200);
    let caps = [
        npc::CAPABILITY_NPC_SERVICE_V1,
        spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    ];
    let spatial_domain = wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
    let snapshot =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: player.position,
            own_identity: player.entity.identity,
            entities: vec![player, old],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let admit = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"npc-rotation-replay",
            client_build_id: "npc-rotation-replay",
            supported_capabilities: &caps,
            deadline: Duration::from_secs(5),
        },
    );
    let server = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id(5))?,
                world_id: wire::WorldId::decode(&id(6))?,
                channel_id: wire::ChannelId::decode(&id(7))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: &caps,
            })?,
        )
        .await?;
        for frame in wire::encode_single_chunk_snapshot(
            1,
            1,
            1,
            &[
                wire::DomainSnapshot {
                    domain_id: spatial_domain,
                    revision: 1,
                    snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    payload: &snapshot,
                },
                wire::DomainSnapshot {
                    domain_id: 2,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &overlay,
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (session, server) = tokio::join!(admit, server);
    server?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));

    let opened = npc::encode_npc_conversation(&npc::NpcConversation {
        open: Some((old.entity, npc::NpcConversationState::Open)),
        lines: vec!["Welcome, traveller.".into()],
    })
    .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 2, npc::STATE_DOMAIN_NPC_CONVERSATION, 0, 1, 1, &opened)?,
    )
    .await?;
    while !link.npc_dialogue_is_visible() || view.npc_at(old_tile) != Some(old.entity) {
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        tokio::task::yield_now().await;
    }
    let dialogue = link.npc_dialogue_panel();
    assert_eq!(dialogue.target, Some(old.entity));

    let rotation =
        spatial::encode_world_spatial_entities_delta(&spatial::WorldSpatialEntitiesDelta {
            content_generation: [1; 32],
            actor_position: player.position,
            enter: vec![replacement],
            update: Vec::new(),
            leave: vec![old.entity],
        })
        .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(
            1,
            3,
            spatial_domain,
            1,
            2,
            spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &rotation,
        )?,
    )
    .await?;
    let closed = npc::encode_npc_conversation(&npc::NpcConversation::default())
        .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 4, npc::STATE_DOMAIN_NPC_CONVERSATION, 1, 2, 1, &closed)?,
    )
    .await?;

    while view.npc_at(new_tile) != Some(replacement.entity) || link.npc_dialogue_is_visible() {
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        tokio::task::yield_now().await;
    }
    assert_eq!(view.npc_at(old_tile), None);
    assert!(!link.npc_dialogue_reply(old.entity, &dialogue.lines, "trade"));
    assert!(link.npc_dialogue_submit(view.npc_at(new_tile).ok_or("replacement")?, "hi"));
    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, npc::COMMAND_TYPE_NPC_TALK_INTENT);
    assert_eq!(
        npc::decode_npc_talk_intent(command.payload).map_err(|error| format!("{error:?}"))?,
        npc::NpcTalkIntent {
            npc_actor: replacement.entity,
            text: "hi".into()
        }
    );
    task.abort();
    Ok(())
}
