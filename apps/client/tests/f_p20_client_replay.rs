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

// Server payloads captured by the dispatch P20 relocation tests with OTERYN_P20_RECORD=1.
const EDRON_SPAWN: &[u8] = &[
    10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155, 239, 8,
    251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 6, 8, 28, 16, 22, 24, 14,
];
const THAIS_SPAWN: &[u8] = &[
    10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155, 239, 8,
    251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 6, 8, 4, 16, 22, 24, 14,
];
const PROMOTION_CONFIRMATION: &[u8] = &[
    10, 20, 10, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 16,
    1, 16, 1, 26, 21, 89, 111, 117, 32, 97, 114, 101, 32, 110, 111, 119, 32, 112, 114, 111, 109,
    111, 116, 101, 100, 46,
];
const EXPIRED_KNIGHT_STATS: &[u8] = &[
    1, 240, 129, 1, 0, 0, 0, 0, 0, 20, 0, 0, 0, 0, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10,
    0, 216, 9, 208, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6,
];
// Expected current-Premium projection. The recording ended in vocation id 6
// and this fixture ends in id 7 for Elite Knight. See BUGS.md.
const ELITE_KNIGHT_STATS: &[u8] = &[
    1, 240, 129, 1, 0, 0, 0, 0, 0, 20, 0, 0, 0, 0, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10,
    0, 216, 9, 208, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7,
];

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
                for (spawn, stats, promotion, x, title) in [
                    (
                        EDRON_SPAWN,
                        ELITE_KNIGHT_STATS,
                        Some(PROMOTION_CONFIRMATION),
                        14,
                        "Elite Knight",
                    ),
                    (THAIS_SPAWN, EXPIRED_KNIGHT_STATS, None, 2, "Knight"),
                ] {
                    tokio::time::timeout(
                        TIMEOUT,
                        consume_replay(spawn, stats, promotion, (x, 11, 7), title),
                    )
                    .await??;
                }
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "P20 client replay thread panicked")?
}
