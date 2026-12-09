use oteryn_client::play::{play_channel, run_session};
use oteryn_protocol_oteryn::{
    ChannelId, CommandStatus, DomainSnapshot, GameSessionId, ServerAcceptedValue,
    ServerResumeAcceptedValue, WorldId, decode_wire_envelope, encode_command_result,
    encode_server_accepted, encode_server_resume_accepted, encode_single_chunk_snapshot,
    skill_display::{CAPABILITY_SKILL_DISPLAY_V1 as DISPLAY, COMMAND_TYPE_SKILL_DISPLAY_QUERY},
    world_object::{
        SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1, STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
        encode_world_object_overlay_snapshot,
    },
    world_spatial::{
        ActorPosition, SNAPSHOT_TYPE_WORLD_SPATIAL_V1, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        WorldSpatialObservation, encode_world_spatial,
    },
};
use oteryn_session::{Admission, CharacterId, Recovery, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);

// Frozen skill-display payload (magic through fishing) with independent trained,
// loyalty-adjusted and current levels and distinct progress for each family.
const RECORDED_DISPLAY: [u8; 224] = [
    20, 0, 194, 1, 0, 0, 0, 0, 0, 0, 232, 3, 0, 0, 0, 0, 0, 0, 148, 17, 21, 0, 195, 1, 0, 0, 0, 0,
    0, 0, 232, 3, 0, 0, 0, 0, 0, 0, 158, 17, 22, 0, 196, 1, 0, 0, 0, 0, 0, 0, 232, 3, 0, 0, 0, 0,
    0, 0, 168, 17, 23, 0, 197, 1, 0, 0, 0, 0, 0, 0, 232, 3, 0, 0, 0, 0, 0, 0, 178, 17, 24, 0, 198,
    1, 0, 0, 0, 0, 0, 0, 232, 3, 0, 0, 0, 0, 0, 0, 188, 17, 25, 0, 199, 1, 0, 0, 0, 0, 0, 0, 232,
    3, 0, 0, 0, 0, 0, 0, 198, 17, 26, 0, 200, 1, 0, 0, 0, 0, 0, 0, 232, 3, 0, 0, 0, 0, 0, 0, 208,
    17, 27, 0, 201, 1, 0, 0, 0, 0, 0, 0, 232, 3, 0, 0, 0, 0, 0, 0, 218, 17, 30, 0, 0, 0, 160, 134,
    1, 0, 0, 0, 0, 0, 41, 9, 10, 23, 0, 24, 0, 25, 0, 26, 0, 27, 0, 28, 0, 29, 0, 30, 0, 1, 30, 0,
    0, 0, 31, 0, 0, 0, 32, 0, 0, 0, 33, 0, 0, 0, 34, 0, 0, 0, 35, 0, 0, 0, 36, 0, 0, 0, 37, 0, 0,
    0,
];

fn fixture_id(marker: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, marker, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44,
        marker,
    ]
}

async fn snapshot(stream: &mut DuplexStream, generation: u64, sequence: u64) -> Result<(), Error> {
    let spatial = encode_world_spatial(&WorldSpatialObservation {
        content_generation: [0x11; 32],
        actor_position: ActorPosition {
            x: 1,
            y: 0,
            floor: 0,
        },
    });
    let overlay =
        encode_world_object_overlay_snapshot(&[]).map_err(|error| format!("{error:?}"))?;
    for frame in encode_single_chunk_snapshot(
        generation,
        generation,
        sequence,
        &[
            DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(stream, &frame).await?;
    }
    Ok(())
}

#[test]
fn skills_hud_keeps_trained_current_and_loyalty_levels_distinct_after_reconnect()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime
                .block_on(async { tokio::time::timeout(DEADLINE, reconnect_and_read_hud()).await? })
        })?
        .join()
        .map_err(|_| "P13 client thread panicked")?
}

async fn reconnect_and_read_hud() -> Result<(), Error> {
    let game_session_id = GameSessionId::decode(&fixture_id(1))?;
    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let admit = async {
        let request = read_frame(&mut server).await?;
        let envelope = decode_wire_envelope(&request)?;
        let bootstrap = envelope.client_bootstrap()?;
        assert_eq!(bootstrap.admission_material, b"p13-admission");
        write_frame(
            &mut server,
            &encode_server_accepted(&ServerAcceptedValue {
                game_session_id,
                world_id: WorldId::decode(&fixture_id(2))?,
                channel_id: ChannelId::decode(&fixture_id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 7,
                schema_revision: 1,
                selected_capabilities: &[DISPLAY],
            })?,
        )
        .await?;
        snapshot(&mut server, 1, 40).await
    };
    let (session, served) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&fixture_id(4))?,
                admission_material: b"p13-admission",
                client_build_id: "p13-hud",
                supported_capabilities: &[DISPLAY],
                deadline: DEADLINE,
            }
        ),
        admit,
    );
    served?;
    let previous = session?.disconnect();
    drop(server);

    let (replacement, mut peer) = tokio::io::duplex(64 * 1024);
    let (published, done) = tokio::sync::oneshot::channel();
    let serving = tokio::spawn(async move {
        let request = read_frame(&mut peer).await?;
        let envelope = decode_wire_envelope(&request)?;
        let resume = envelope.client_resume()?;
        assert_eq!(resume.game_session_id, game_session_id);
        assert_eq!(resume.last_applied_server_sequence, 40);
        assert_eq!(resume.reconnect_material, b"p13-reconnect");
        write_frame(
            &mut peer,
            &encode_server_resume_accepted(&ServerResumeAcceptedValue {
                game_session_id,
                connection_generation: 2,
                current_server_sequence: 42,
                next_command_id: 7,
                schema_revision: 1,
                selected_capabilities: &[DISPLAY],
            })?,
        )
        .await?;
        snapshot(&mut peer, 2, 42).await?;

        let frame = read_frame(&mut peer).await?;
        let command = decode_wire_envelope(&frame)?.client_command(2)?;
        assert_eq!(
            (command.command_id, command.command_type),
            (7, COMMAND_TYPE_SKILL_DISPLAY_QUERY)
        );
        assert!(command.payload.is_empty());
        write_frame(
            &mut peer,
            &encode_command_result(2, 43, 7, CommandStatus::Accepted, &RECORDED_DISPLAY)?,
        )
        .await?;
        done.await?;
        Ok::<(), Error>(())
    });
    let session = Session::resume(
        replacement,
        previous,
        Recovery {
            reconnect_material: b"p13-reconnect",
            schema_revision: 1,
            client_build_id: "p13-hud",
            deadline: DEADLINE,
            appearance_items: None,
        },
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    let play = tokio::spawn(run_session(session, commands, outbox));
    while !link.skill_progress_panel().complete_selected {
        tokio::task::yield_now().await;
    }
    assert!(link.skills_widget().rows.is_empty());
    link.skills_widget_request();
    let widget = loop {
        let widget = link.skills_widget();
        if !widget.rows.is_empty() {
            break widget;
        }
        tokio::task::yield_now().await;
    };
    let actual: Vec<_> = widget
        .rows
        .iter()
        .map(|row| {
            (
                row.family,
                row.trained,
                row.current,
                row.loyalty,
                row.progress,
            )
        })
        .collect();
    let expected: Vec<_> = (0_u8..8)
        .map(|family| {
            let index = u16::from(family);
            (
                family,
                20 + index,
                Some(30 + u32::from(family)),
                Some(23 + index),
                Some(4500 + 10 * index),
            )
        })
        .collect();
    published.send(()).map_err(|_| "recorded peer closed")?;
    serving.await??;
    drop(link);
    play.await?;
    assert_eq!(actual, expected);
    Ok(())
}
