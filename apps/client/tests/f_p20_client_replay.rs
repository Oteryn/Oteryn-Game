use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_client_ui::cyclopedia_character::{Intent, overview_cards};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPS: &[u32] = &[
    wire::npc_service::CAPABILITY_NPC_SERVICE_V1,
    wire::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
    wire::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
];
const TIMEOUT: Duration = Duration::from_secs(10);

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn replay_join(peer: &mut DuplexStream, spawn_payload: &[u8]) -> Result<(), Error> {
    let request = read_frame(peer).await?;
    assert_eq!(
        wire::decode_wire_envelope(&request)?.message_type(),
        wire::MessageType::ClientBootstrap
    );
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: spawn_payload,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn admit(
    peer: &mut DuplexStream,
    client: DuplexStream,
    spawn_payload: &[u8],
) -> Result<Session<DuplexStream>, Error> {
    let ((), session) = tokio::try_join!(replay_join(peer, spawn_payload), async {
        Ok::<_, Error>(
            Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: wire::CharacterId::decode(&id(4))?,
                    admission_material: b"p20-replay",
                    client_build_id: "p20-replay",
                    supported_capabilities: CAPS,
                    deadline: TIMEOUT,
                },
            )
            .await?,
        )
    })?;
    Ok(session)
}

async fn consume_replay(
    spatial: &[u8],
    stats: &[u8],
    promotion: Option<&[u8]>,
    expected_position: (i32, i32, i16),
    expected_vocation: &str,
) -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(1 << 16);
    let session = admit(&mut peer, client, spatial).await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (x, y, floor) = expected_position;
    let origin = view.scene().view().origin();
    let wanted_origin = oteryn_client_simulation::scene::scene_origin((x, y));
    assert_eq!(
        (origin.x, origin.y, view.floor()),
        (wanted_origin.0, wanted_origin.1, floor)
    );

    let (link, commands, outbox) = play_channel();
    let client = tokio::spawn(run_session(session, commands, outbox));
    while !link.cyclopedia_character_panel().selected {
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        tokio::task::yield_now().await;
    }
    let mut sequence = 2;
    if let Some(promotion) = promotion {
        use wire::npc_service as npc;
        let decoded =
            npc::decode_npc_conversation(promotion).map_err(|error| format!("{error:?}"))?;
        let (speaker, _) = decoded.open.ok_or("recorded NPC conversation")?;
        assert!(link.npc_dialogue_submit(speaker, "yes"));
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, npc::COMMAND_TYPE_NPC_TALK_INTENT);
        assert_eq!(
            npc::decode_npc_talk_intent(command.payload)
                .map_err(|error| format!("{error:?}"))?
                .text,
            "yes"
        );
        let result = npc::encode_npc_intent_result(npc::NpcIntentDisposition::Ok);
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                sequence,
                command.command_id,
                wire::CommandStatus::Accepted,
                &result,
            )?,
        )
        .await?;
        sequence += 1;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                sequence,
                npc::STATE_DOMAIN_NPC_CONVERSATION,
                0,
                1,
                npc::DELTA_TYPE_NPC_CONVERSATION_V1,
                promotion,
            )?,
        )
        .await?;
        sequence += 1;
        while link.npc_dialogue_panel().lines.is_empty() {
            view.tick(&link).map_err(|error| format!("{error:?}"))?;
            tokio::task::yield_now().await;
        }
        assert_eq!(link.npc_dialogue_panel().lines, ["You are now promoted."]);
    }

    assert!(link.cyclopedia_character_request(Intent::Tab));
    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        wire::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB
    );
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            sequence,
            command.command_id,
            wire::CommandStatus::Accepted,
            stats,
        )?,
    )
    .await?;
    while link.cyclopedia_character_panel().request_pending() {
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        tokio::task::yield_now().await;
    }
    let cards = overview_cards(&link.cyclopedia_character_panel());
    assert!(
        cards.contains(&("Vocation", expected_vocation.into())),
        "{cards:?}"
    );
    drop(link);
    client.await?;
    Ok(())
}

#[test]
fn promotion_confirmation_and_expired_reentry_project_vocation_and_spawn() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                use wire::cyclopedia_character::{GeneralStats, TabExtension, TabView};
                use wire::npc_service::{NpcConversation, NpcConversationState};
                use wire::world_spatial::{ActorPosition, WorldSpatialObservation};
                let conversation = wire::npc_service::encode_npc_conversation(&NpcConversation {
                    open: Some((
                        wire::world_spatial_entities::EntityRef {
                            identity: id(5),
                            generation: 1,
                        },
                        NpcConversationState::Open,
                    )),
                    lines: vec!["You are now promoted.".into()],
                })
                .map_err(|e| format!("{e:?}"))?;
                for (x, vocation, title, promotion) in [
                    (14, 7, "Elite Knight", Some(conversation.as_slice())),
                    (2, 3, "Knight", None),
                ] {
                    let spawn =
                        wire::world_spatial::encode_world_spatial(&WorldSpatialObservation {
                            content_generation: [0x11; 32],
                            actor_position: ActorPosition { x, y: 11, floor: 7 },
                        });
                    let stats = TabView::GeneralStats(GeneralStats {
                        level: 20,
                        ..Default::default()
                    })
                    .encode_extended(&TabExtension {
                        vocation_id: Some(vocation),
                        deaths: None,
                    })
                    .map_err(|e| format!("{e:?}"))?;
                    tokio::time::timeout(
                        TIMEOUT,
                        consume_replay(&spawn, &stats, promotion, (x, 11, 7), title),
                    )
                    .await??;
                }
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "P20 client replay thread panicked")?
}
