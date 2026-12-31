use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::chat::{ChatPanel, Mode, panel_text};
use oteryn_protocol_oteryn::{self as wire, chat};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CHAT: u32 = chat::CAPABILITY_CHAT_V1;
const LINE: &str = "Meet at the bridge";

// Typed payloads captured from the composed PostgreSQL dispatch case
// say_whisper_and_yell_reach_the_exact_audience_with_recipient_specific_text
// with OTERYN_TEST_RECORD_S18=1. The peer supplies this connection's envelope.
const RECIPIENT_LINES: [&[u8]; 3] = [
    &[
        8, 1, 18, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 24, 1,
        34, 12, 70, 105, 120, 116, 117, 114, 101, 32, 72, 101, 114, 111, 40, 1, 58, 9, 77, 101,
        101, 116, 32, 104, 101, 114, 101, 66, 8, 8, 200, 1, 16, 200, 1, 24, 14,
    ],
    &[
        8, 1, 18, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 24, 1,
        34, 12, 70, 105, 120, 116, 117, 114, 101, 32, 72, 101, 114, 111, 40, 2, 58, 6, 112, 115,
        112, 115, 112, 115, 66, 8, 8, 200, 1, 16, 200, 1, 24, 14,
    ],
    &[
        8, 1, 18, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 24, 1,
        34, 12, 70, 105, 120, 116, 117, 114, 101, 32, 72, 101, 114, 111, 40, 3, 58, 9, 77, 69, 69,
        84, 32, 72, 69, 82, 69, 66, 8, 8, 200, 1, 16, 200, 1, 24, 14,
    ],
];
const YELL_REFUSAL: &[u8] = &[8, 3, 16, 30];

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
                x: 108,
                y: 106,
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

    for (offset, payload) in RECIPIENT_LINES.into_iter().enumerate() {
        let revision = u64::try_from(offset)? + 1;
        write_frame(
            &mut server,
            &wire::encode_state_delta(
                1,
                revision + 1,
                chat::STATE_DOMAIN_CHAT,
                revision - 1,
                revision,
                chat::DELTA_TYPE_CHAT_LINE_V1,
                payload,
            )?,
        )
        .await?;
    }

    let accepted = chat::encode_chat_intent_result(&chat::ChatIntentResult {
        disposition: chat::ChatDisposition::Ok,
        wait_seconds: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    for (command_id, result) in [(1, YELL_REFUSAL), (2, accepted.as_slice())] {
        let frame = read_frame(&mut server).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_id, command_id);
        assert_eq!(command.command_type, chat::COMMAND_TYPE_CHAT_INTENT);
        assert_eq!(
            chat::decode_chat_intent(command.payload).map_err(|error| format!("{error:?}"))?,
            chat::ChatIntent::Say {
                mode: chat::ChatSpeechMode::Yell,
                text: LINE.into()
            }
        );
        write_frame(
            &mut server,
            &wire::encode_command_result(
                1,
                4 + command_id,
                command_id,
                wire::CommandStatus::Accepted,
                result,
            )?,
        )
        .await?;
    }
    assert_eq!(server.read(&mut [0]).await?, 0);
    Ok(())
}

/// The line after its `HH:MM ` arrival time, or `None` without one.
fn after_time(line: &str) -> Option<&str> {
    let (time, rest) = line.split_once(' ')?;
    let (hours, minutes) = time.split_once(':')?;
    let two_digits = |part: &str| part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit());
    (two_digits(hours) && two_digits(minutes)).then_some(rest)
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
                    .map(after_time)
                    .collect::<Option<_>>()
                    .ok_or_else(|| format!("a line without its time: {rendered}"))?;
                assert_eq!(
                    lines,
                    [
                        "Fixture Hero: Meet here",
                        "Fixture Hero: pspsps",
                        "Fixture Hero: MEET HERE",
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
