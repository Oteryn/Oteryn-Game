use oteryn_client::play::{PlayEvent, PlayLink, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

const DEADLINE: Duration = Duration::from_secs(5);
const CAPABILITIES: &[u32] = &[75];
// Domain 40 payload bytes from the v1 wire layout (epoch field 1, minutes field 2).
const EPOCH_7_MINUTE_5: &[u8] = &[0x08, 7, 0x10, 5];
const EPOCH_7_MINUTE_1: &[u8] = &[0x08, 7, 0x10, 1];
const EPOCH_8_MINUTE_5: &[u8] = &[0x08, 8, 0x10, 5];

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn start_epoch(
    epoch: u8,
) -> Result<(PlayLink, DuplexStream, tokio::task::JoinHandle<()>), Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let server = async {
        read_frame(&mut peer).await?;
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(epoch))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?;
        write_frame(&mut peer, &accepted).await?;
        let spatial = wire::world_spatial::encode_world_spatial(
            &wire::world_spatial::WorldSpatialObservation {
                content_generation: [0x11; 32],
                actor_position: wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 200,
                    floor: 0,
                },
            },
        );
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
                    domain_id: 40,
                    revision: 0,
                    snapshot_type: 1,
                    payload: &[0x08, 1],
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<(), Error>(())
    };
    let character_id = wire::CharacterId::decode(&id(4))?;
    let (server, session) = tokio::time::timeout(DEADLINE, async {
        tokio::join!(
            server,
            Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id,
                    admission_material: b"server-save",
                    client_build_id: "server-save-countdown-fixture",
                    supported_capabilities: CAPABILITIES,
                    deadline: DEADLINE,
                }
            )
        )
    })
    .await?;
    server?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    Ok((link, peer, task))
}

async fn show_notice(
    peer: &mut DuplexStream,
    link: &PlayLink,
    revision: u64,
    sequence: u64,
    payload: &[u8],
    minutes: u8,
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_state_delta(1, sequence, 40, revision, revision + 1, 1, payload)?,
    )
    .await?;
    tokio::time::timeout(DEADLINE, async {
        let mut observations = tokio::time::interval(Duration::from_millis(1));
        while link.notices_panel().save_minutes != Some(minutes) {
            observations.tick().await;
        }
    })
    .await
    .map_err(|_| {
        format!(
            "expected {minutes} minute(s), panel was {:?}",
            link.notices_panel().save_minutes
        )
    })?;
    assert!(
        oteryn_client_ui::tutorial_notices::panel_text(&link.notices_panel())
            .contains(&format!("server save in {minutes} minute"))
    );
    Ok(())
}

#[test]
fn recorded_countdown_refreshes_and_fresh_epoch_clears_completed_warning() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let (old, mut peer, task) = start_epoch(7).await?;
                    show_notice(&mut peer, &old, 0, 2, EPOCH_7_MINUTE_5, 5).await?;
                    show_notice(&mut peer, &old, 1, 3, EPOCH_7_MINUTE_1, 1).await?;
                    drop(peer);
                    tokio::time::timeout(DEADLINE, task).await??;

                    let (current, mut peer, task) = start_epoch(8).await?;
                    // Wait for a live update from the new session before inspecting its panel.
                    let position = wire::world_spatial::ActorPosition {
                        x: 101,
                        y: 200,
                        floor: 0,
                    };
                    let marker = wire::world_spatial::encode_world_spatial(
                        &wire::world_spatial::WorldSpatialObservation {
                            content_generation: [0x11; 32],
                            actor_position: position,
                        },
                    );
                    write_frame(
                        &mut peer,
                        &wire::encode_state_delta(1, 2, 1, 1, 2, 1, &marker)?,
                    )
                    .await?;
                    tokio::time::timeout(DEADLINE, async {
                        let mut observations = tokio::time::interval(Duration::from_millis(1));
                        loop {
                            match current.poll() {
                                Some(PlayEvent::Pushed(pushed)) if pushed.own == Some(position) => {
                                    return Ok(());
                                }
                                Some(PlayEvent::Ended(class)) => {
                                    return Err(format!(
                                        "epoch 8 ended before publishing position: {class:?}"
                                    ));
                                }
                                _ => {
                                    observations.tick().await;
                                }
                            }
                        }
                    })
                    .await??;
                    let panel = current.notices_panel();
                    assert!(panel.save_selected);
                    assert_eq!(panel.save_minutes, None);
                    assert!(
                        oteryn_client_ui::tutorial_notices::panel_text(&panel)
                            .contains("No server-save announcement received.")
                    );
                    // Sequence 2 was the position update. The fresh countdown domain still starts at revision 0.
                    show_notice(&mut peer, &current, 0, 3, EPOCH_8_MINUTE_5, 5).await?;
                    drop(peer);
                    tokio::time::timeout(DEADLINE, task).await??;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "countdown client fixture panicked")?
}
