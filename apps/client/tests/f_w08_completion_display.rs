use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::animus_mastery::{AnimusPanel, panel_text};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::animus_mastery::{
    CAPABILITY_ANIMUS_MASTERY_V1, CAPABILITY_ANIMUS_MASTERY_XP_V1,
    COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPS: &[u32] = &[
    CAPABILITY_ANIMUS_MASTERY_V1,
    CAPABILITY_ANIMUS_MASTERY_XP_V1,
];
const DEADLINE: Duration = Duration::from_secs(5);

// CommandResult captured by the PostgreSQL four-wave survivor case.
const COMPLETION_REPLY: &[u8] = &[
    0x08, 0x08, 0x10, 0x01, 0x18, 0x01, 0x22, 0x1f, 0x08, 0x01, 0x10, 0x01, 0x2a, 0x19, 0xc8, 0x00,
    0x01, 0x00, 0x01, 0x13, 0x6f, 0x74, 0x65, 0x72, 0x79, 0x6e, 0x3a, 0x63, 0x72, 0x65, 0x61, 0x74,
    0x75, 0x72, 0x65, 0x2e, 0x72, 0x61, 0x74,
];

#[test]
fn f_w08_recorded_completion_displays_the_new_mastery_and_exact_xp_bonus() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (client, mut peer) = tokio::io::duplex(64 * 1024);
                    let (session, startup) = tokio::join!(
                        Session::admit(
                            client,
                            Admission {
                                appearance_items: None,
                                schema_revision: 1,
                                character_id: wire::CharacterId::decode(&id(4))?,
                                admission_material: b"animus-completion",
                                client_build_id: "animus-completion-test",
                                supported_capabilities: CAPS,
                                deadline: DEADLINE,
                            }
                        ),
                        admit_peer(&mut peer)
                    );
                    startup?;
                    let (link, commands, outbox) = play_channel();
                    let task = tokio::spawn(run_session(session?, commands, outbox));
                    wait_for_panel(&link, |panel| panel.xp_selected).await?;
                    assert!(
                        link.animus_input(&[NormalizedInputEvent::Key {
                            code: KeyCode::new(4)?,
                            state: ButtonState::Pressed,
                            modifiers: Modifiers::one(Modifier::Control)
                                .with(Modifier::Alt)
                                .with(Modifier::Shift),
                            repeat: false,
                        }])
                    );
                    let command = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
                    let result = wire::decode_wire_envelope(COMPLETION_REPLY)?;
                    let request = wire::decode_wire_envelope(&command)?
                        .client_command(result.connection_generation())?;
                    assert_eq!(request.command_type, COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY);
                    assert_eq!(request.payload, [0, 0, 0, 50]);
                    assert_eq!(
                        request.command_id,
                        wire::decode_command_result(result.payload())?.command_id
                    );
                    write_frame(&mut peer, COMPLETION_REPLY).await?;
                    let panel = wait_for_panel(&link, |panel| panel.loaded).await?;
                    assert_eq!(panel.keys, ["oteryn:creature.rat"]);
                    assert_eq!(panel.xp_bonus_basis_points, Some(200));
                    let text = panel_text(&panel);
                    assert!(text.contains("Completed species: 1"));
                    assert!(text.lines().any(|line| line == "rat"));
                    assert!(text.contains("+2.00% XP for each mastered species"));
                    drop(peer);
                    tokio::time::timeout(DEADLINE, task).await??;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "Animus replay thread panicked")?
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn admit_peer(peer: &mut DuplexStream) -> Result<(), Error> {
    let envelope = wire::decode_wire_envelope(COMPLETION_REPLY)?;
    assert_eq!(envelope.message_type(), wire::MessageType::CommandResult);
    let result = wire::decode_command_result(envelope.payload())?;
    assert_eq!(result.status, wire::CommandStatus::Accepted);
    let generation = envelope.connection_generation();
    let baseline = envelope
        .server_sequence()
        .checked_sub(1)
        .ok_or("reply sequence")?;
    tokio::time::timeout(DEADLINE, read_frame(peer)).await??;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: generation,
            current_server_sequence: baseline,
            next_command_id: result.command_id,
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
        generation,
        1,
        baseline,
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
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn wait_for_panel(
    link: &PlayLink,
    predicate: impl Fn(&AnimusPanel) -> bool,
) -> Result<AnimusPanel, Error> {
    Ok(tokio::time::timeout(DEADLINE, async {
        loop {
            let panel = link.animus_panel();
            if predicate(&panel) {
                return panel;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?)
}
