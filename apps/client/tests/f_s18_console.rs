use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::chat::{ChatPanel, Mode, panel_text};
use oteryn_protocol_oteryn::{self as wire, chat};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::{num::NonZeroU64, time::Duration};
use tokio::io::{AsyncReadExt, DuplexStream};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CHAT: u32 = chat::CAPABILITY_CHAT_V1;
const LINE: &str = "Meet at the bridge";

fn id(marker: u8) -> [u8; 16] {
    let mut value = [marker; 16];
    value[6] = 0x70;
    value[8] = 0x80;
    value
}

async fn publish_chat(mut server: DuplexStream) -> TestResult {
    read_frame(&mut server).await?;
    write_frame(
        &mut server,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &[CHAT],
        })?,
    )
    .await?;
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [0x11; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 104,
                y: 100,
                floor: 7,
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
                revision: 0,
                snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                payload: &rooms,
            },
        ],
    )? {
        write_frame(&mut server, &frame).await?;
    }

    use chat::ChatSpeechMode::{Say, Whisper, Yell};
    // Recipient-side fixture. The redacted whisper is the only text on the wire.
    for (revision, mode, text) in [(1, Say, LINE), (2, Whisper, "pspsps"), (3, Yell, "WAIT UP")] {
        let payload = chat::encode_chat_line(&chat::ChatLine::Local {
            speaker: chat::ChatSpeaker {
                identity: id(5),
                generation: NonZeroU64::MIN,
            },
            speaker_name: "Fixture Hero".into(),
            mode,
            text: text.into(),
            position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        })
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut server,
            &wire::encode_state_delta(
                1,
                revision + 1,
                chat::STATE_DOMAIN_CHAT,
                revision - 1,
                revision,
                chat::DELTA_TYPE_CHAT_LINE_V1,
                &payload,
            )?,
        )
        .await?;
    }

    for (command_id, disposition, wait_seconds) in [
        (1, chat::ChatDisposition::Exhausted, 30),
        (2, chat::ChatDisposition::Ok, 0),
    ] {
        let frame = read_frame(&mut server).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_id, command_id);
        assert_eq!(command.command_type, chat::COMMAND_TYPE_CHAT_INTENT);
        assert_eq!(
            chat::decode_chat_intent(command.payload).map_err(|error| format!("{error:?}"))?,
            chat::ChatIntent::Say {
                mode: Yell,
                text: LINE.into()
            }
        );
        // A valid chat command has a typed disposition inside an accepted envelope.
        let result = chat::encode_chat_intent_result(&chat::ChatIntentResult {
            disposition,
            wait_seconds,
        })
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut server,
            &wire::encode_command_result(
                1,
                4 + command_id,
                command_id,
                wire::CommandStatus::Accepted,
                &result,
            )?,
        )
        .await?;
    }
    assert_eq!(server.read(&mut [0]).await?, 0);
    Ok(())
}

async fn panel_when(link: &PlayLink, ready: impl Fn(&ChatPanel) -> bool) -> TestResult<ChatPanel> {
    Ok(tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let panel = link.chat_panel();
            if ready(&panel) {
                return panel;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?)
}

#[test]
fn native_console_labels_recipient_speech_and_allows_retry_after_yell_refusal() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let (client, server) = tokio::io::duplex(16 * 1024);
                let peer = tokio::spawn(publish_chat(server));
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: wire::CharacterId::decode(&id(4))?,
                        admission_material: b"s18-console",
                        client_build_id: "s18-console-test",
                        supported_capabilities: &[CHAT],
                        deadline: Duration::from_secs(5),
                    },
                )
                .await?;
                let (link, incoming, outbox) = play_channel();
                let player = tokio::spawn(run_session(session, incoming, outbox));
                let panel =
                    panel_when(&link, |panel| panel.selected && panel.lines.len() == 3).await?;
                let rendered = panel_text(&panel);
                let lines: Vec<_> = rendered
                    .lines()
                    .filter(|line| line.contains("Fixture Hero:"))
                    .collect();
                assert_eq!(
                    lines,
                    [
                        "[Say] Fixture Hero: Meet at the bridge",
                        "[Whisper] Fixture Hero: pspsps",
                        "[Yell] Fixture Hero: WAIT UP",
                    ]
                );

                link.chat_text(LINE.into());
                link.chat_request(Mode::Yell, "");
                let refused = panel_when(&link, |panel| panel.feedback.is_some()).await?;
                assert_eq!(
                    refused.feedback.as_deref(),
                    Some("Wait 30 seconds before speaking")
                );
                assert!(!refused.pending);
                assert_eq!(refused.text, LINE);
                assert_eq!(refused.lines, panel.lines);

                link.chat_request(Mode::Yell, "");
                let accepted =
                    panel_when(&link, |panel| !panel.pending && panel.feedback.is_none()).await?;
                assert_eq!(accepted.lines, panel.lines);
                drop(link);
                tokio::time::timeout(Duration::from_secs(5), player).await??;
                tokio::time::timeout(Duration::from_secs(5), peer).await???;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "S18 client case panicked")?
}
