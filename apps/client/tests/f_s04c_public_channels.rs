use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::chat::{ChannelEntry, ChannelTab, Mode};
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::chat::{
    self, ChatDisposition, ChatIntent, ChatLine, ChatRoom, ChatRoomSet,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[7, 80, 259];
const DEADLINE: Duration = Duration::from_secs(5);

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn admission(peer: &mut DuplexStream) -> Result<(), Error> {
    let bootstrap = read_frame(peer).await?;
    assert_eq!(
        wire::decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities,
        CAPS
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
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [0x11; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 200,
                floor: 0,
            },
        });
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
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: chat::STATE_DOMAIN_CHAT,
                revision: 1,
                snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                payload: &chat::encode_chat_rooms(ChatRoomSet::default()),
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn respond(
    peer: &mut DuplexStream,
    command_id: u64,
    sequence: u64,
    intent: ChatIntent,
    disposition: ChatDisposition,
    wait_seconds: u32,
) -> Result<(), Error> {
    let payload = chat::encode_chat_intent(&intent).map_err(|error| format!("{error:?}"))?;
    // Every ordinary command names the admitted GameSession `id(1)` (field 16).
    let expected = wire::encode_client_command_for_session(
        1,
        &wire::ClientCommandValue {
            command_id,
            command_type: chat::COMMAND_TYPE_CHAT_INTENT,
            payload: &payload,
        },
        &id(1),
    )?;
    let received = tokio::time::timeout(DEADLINE, read_frame(peer))
        .await
        .map_err(|_| format!("client did not send chat command {command_id}"))??;
    assert_eq!(received, expected, "chat command {command_id}");
    let payload = chat::encode_chat_intent_result(&chat::ChatIntentResult {
        disposition,
        wait_seconds,
    })
    .map_err(|error| format!("{error:?}"))?;
    write_frame(
        peer,
        &wire::encode_command_result(
            1,
            sequence,
            command_id,
            wire::CommandStatus::Accepted,
            &payload,
        )?,
    )
    .await?;
    Ok(())
}

async fn rooms(
    peer: &mut DuplexStream,
    sequence: u64,
    base: u64,
    rooms: ChatRoomSet,
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_state_delta(
            1,
            sequence,
            chat::STATE_DOMAIN_CHAT,
            base,
            base + 1,
            chat::DELTA_TYPE_CHAT_ROOMS_V1,
            &chat::encode_chat_rooms(rooms),
        )?,
    )
    .await?;
    Ok(())
}

async fn wait_for(
    link: &PlayLink,
    phase: &str,
    ready: impl Fn(&PlayLink) -> bool,
) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !ready(link) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("client did not publish {phase}"))?;
    Ok(())
}

#[test]
fn public_chat_wire_updates_mute_feedback_and_deselects_a_revoked_room() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let (client, mut peer) = tokio::io::duplex(64 * 1024);
                let (startup, session) = tokio::join!(
                    admission(&mut peer),
                    Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: wire::CharacterId::decode(&id(4))?,
                            admission_material: b"public-channels",
                            client_build_id: "public-channels-test",
                            supported_capabilities: CAPS,
                            deadline: DEADLINE,
                        }
                    ),
                );
                startup?;
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(session?, commands, outbox));
                tokio::time::timeout(DEADLINE * 8, async {
                    wait_for(&link, "public chat admission", |link| {
                        link.chat_public_panel().selected && link.chat_panel().selected
                    })
                    .await?;
                    link.chat_open_entry(&ChannelEntry::Room(ChatRoom::Help));
                    assert!(
                        link.chat_public_panel().pending,
                        "Help open was not enqueued: {:?}",
                        link.chat_panel().feedback
                    );
                    respond(
                        &mut peer,
                        1,
                        2,
                        ChatIntent::OpenRoom(ChatRoom::Help),
                        ChatDisposition::Ok,
                        0,
                    )
                    .await?;
                    let mut open = ChatRoomSet::default();
                    open.insert(ChatRoom::Help);
                    rooms(&mut peer, 3, 1, open).await?;
                    let selected = ChannelTab::Room(ChatRoom::Help);
                    wait_for(&link, "selected Help tab", |link| {
                        link.chat_panel().console.current.as_ref() == Some(&selected)
                    })
                    .await?;

                    let announcement = ChatLine::Room {
                        room: ChatRoom::Help,
                        speaker_name: "Ada Tutor".into(),
                        text: concat!(
                            "Player One has been muted by Ada Tutor ",
                            "for using Help Channel inappropriately."
                        )
                        .into(),
                    };
                    let line = chat::encode_chat_line(&announcement)
                        .map_err(|error| format!("{error:?}"))?;
                    write_frame(
                        &mut peer,
                        &wire::encode_state_delta(
                            1,
                            4,
                            chat::STATE_DOMAIN_CHAT,
                            2,
                            3,
                            chat::DELTA_TYPE_CHAT_LINE_V1,
                            &line,
                        )?,
                    )
                    .await?;
                    wait_for(&link, "Help moderation line", |link| {
                        link.chat_public_panel().lines.as_slice()
                            == std::slice::from_ref(&announcement)
                    })
                    .await?;

                    for (command, seconds, feedback) in [
                        (2, 180, "Wait 180 seconds before speaking"),
                        (3, 1, "Wait 1 seconds before speaking"),
                    ] {
                        link.chat_text("Can I speak now?".into());
                        link.chat_request(Mode::Say, "");
                        respond(
                            &mut peer,
                            command,
                            command + 3,
                            ChatIntent::Room {
                                room: ChatRoom::Help,
                                text: "Can I speak now?".into(),
                            },
                            ChatDisposition::Muted,
                            seconds,
                        )
                        .await?;
                        wait_for(&link, "mute result", |link| !link.chat_panel().pending).await?;
                        assert_eq!(link.chat_panel().feedback.as_deref(), Some(feedback));
                        assert_eq!(link.chat_public_panel().feedback.as_deref(), Some(feedback));
                        assert_eq!(link.chat_panel().console.current.as_ref(), Some(&selected));
                    }

                    link.chat_open_entry(&ChannelEntry::Room(ChatRoom::Tutor));
                    respond(
                        &mut peer,
                        4,
                        7,
                        ChatIntent::OpenRoom(ChatRoom::Tutor),
                        ChatDisposition::Ok,
                        0,
                    )
                    .await?;
                    let mut tutor_open = open;
                    tutor_open.insert(ChatRoom::Tutor);
                    rooms(&mut peer, 8, 3, tutor_open).await?;
                    let tutor = ChannelTab::Room(ChatRoom::Tutor);
                    wait_for(&link, "selected Tutor tab", |link| {
                        link.chat_panel().console.current.as_ref() == Some(&tutor)
                    })
                    .await?;

                    rooms(&mut peer, 9, 4, open).await?;
                    wait_for(&link, "Tutor room revocation", |link| {
                        !link.chat_public_panel().rooms.contains(ChatRoom::Tutor)
                    })
                    .await?;
                    // The revoked tab stays until the player leaves it, so its draft goes nowhere.
                    assert_eq!(link.chat_panel().console.current, Some(tutor));
                    link.chat_text("For the tutors".into());
                    link.chat_request(Mode::Say, "");
                    let panel = link.chat_panel();
                    assert!(!panel.pending);
                    assert_eq!(panel.feedback.as_deref(), Some("This channel is not open"));
                    link.chat_close_current();
                    let console = link.chat_panel().console;
                    assert_eq!(console.channels.as_slice(), std::slice::from_ref(&selected));
                    assert_eq!(console.current, Some(selected));
                    Ok::<(), Error>(())
                })
                .await??;
                drop(link);
                tokio::time::timeout(DEADLINE, task).await??;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "public channels client test thread panicked")?
}
