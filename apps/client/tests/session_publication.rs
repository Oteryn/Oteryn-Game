use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn spatial() -> Vec<u8> {
    wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
        content_generation: [0x11; 32],
        actor_position: wire::world_spatial::ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        },
    })
}

async fn admit_peer(
    peer: &mut DuplexStream,
    caps: &[u32],
    extra: wire::DomainSnapshot<'_>,
) -> Result<(), Error> {
    read_frame(peer).await?;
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
            selected_capabilities: caps,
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
                payload: &spatial(),
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            extra,
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn admit(
    client: DuplexStream,
    peer: &mut DuplexStream,
    caps: &[u32],
    extra: wire::DomainSnapshot<'_>,
) -> Result<Session<DuplexStream>, Error> {
    let (admission, session) = tokio::join!(
        admit_peer(peer, caps, extra),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"publication",
                client_build_id: "native-session-publication",
                supported_capabilities: caps,
                deadline: Duration::from_secs(5),
            }
        )
    );
    admission?;
    Ok(session?)
}

#[test]
fn recovery_presentation_releases_approved_support_and_discards_stale_gameplay() -> Result<(), Error>
{
    use oteryn_client::{
        about::review_survey_at,
        crash_report::{CrashReport, review_pending_at},
        input::StepDir,
    };
    use wire::activity_scope::{ActivityScope, ActivityScopeSnapshot, encode_activity_scope};
    use wire::support_intake::{CRASH, SURVEY, decode_submission};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                let fixture = tempfile::tempdir()?;
                let dir = fixture.path();
                let pending = dir.join("pending-crash.txt");
                let crash = dir.join("approved-crash.txt");
                let survey = dir.join("approved-survey.txt");
                CrashReport::capture(Some("client.rs"), 42).save(&pending, true)?;
                assert!(review_pending_at(&pending, &crash, |_| true)?);
                assert!(review_survey_at(&survey, |_| true)?);

                let caps = [117, 462];
                let recovery = encode_activity_scope(&ActivityScopeSnapshot {
                    handoff: id(5),
                    source_session: id(6),
                    session: id(1),
                    scope: ActivityScope::Channel {
                        world: id(2),
                        channel: id(3),
                    },
                    scope_generation: 1,
                    connection_generation: 1,
                    lease_generation: 1,
                    selection: caps.to_vec(),
                    requires_ack: false,
                })
                .map_err(|error| format!("{error:?}"))?;
                let (client, mut peer) = tokio::io::duplex(64 * 1024);
                let session = admit(
                    client,
                    &mut peer,
                    &caps,
                    wire::DomainSnapshot {
                        domain_id: 99,
                        revision: 1,
                        snapshot_type: 1,
                        payload: &recovery,
                    },
                )
                .await?;
                let mut view = PlayView::from_join(session.join_snapshot())?;
                let (link, commands, outbox) = play_channel();
                link.queue_support_at(dir);
                link.request(StepDir::North);
                let task = tokio::spawn(run_session(session, commands, outbox));
                assert!(
                    tokio::time::timeout(Duration::from_millis(60), read_frame(&mut peer))
                        .await
                        .is_err(),
                    "command sent before scope presentation"
                );
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !view.combat_status().contains("Returned to the channel.") {
                        view.tick(&link).map_err(|error| format!("{error:?}"))?;
                        tokio::task::yield_now().await;
                    }
                    Ok::<(), String>(())
                })
                .await??;
                for (sequence, kind, path) in [(2, CRASH, &crash), (3, SURVEY, &survey)] {
                    let frame = tokio::time::timeout(Duration::from_secs(3), read_frame(&mut peer))
                        .await
                        .map_err(|_| format!("approved support command {kind} was lost"))??;
                    let envelope = wire::decode_wire_envelope(&frame)?;
                    let command = envelope.client_command(1)?;
                    assert_eq!(command.command_type, kind);
                    assert_eq!(
                        decode_submission(command.payload).map_err(|error| format!("{error:?}"))?,
                        std::fs::read_to_string(path)?
                    );
                    write_frame(
                        &mut peer,
                        &wire::encode_command_result(
                            1,
                            sequence,
                            command.command_id,
                            wire::CommandStatus::Accepted,
                            &[1],
                        )?,
                    )
                    .await?;
                }
                tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        let chat = link.chat_panel();
                        let notices = chat
                            .console
                            .notices
                            .text(chat.console.filters, chat.console.display);
                        if notices.contains("Crash report delivered.")
                            && notices.contains("Survey delivered.")
                        {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                })
                .await?;
                assert!(!crash.exists());
                assert!(!survey.exists());
                drop(link);
                tokio::time::timeout(Duration::from_secs(3), task).await??;
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "support recovery test thread failed")?
}
