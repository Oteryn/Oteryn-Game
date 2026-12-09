//! Replay typed S12 wire payloads through the native session and its feature panels.
use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::player_report::Intent;
use oteryn_protocol_oteryn::{self as wire, analyser, logout, player_report, staff, staff_tools};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPS: &[u32] = &[
    analyser::CAPABILITY_ANALYSER_V1,
    logout::CAPABILITY_LOGOUT_V1,
    staff::CAPABILITY_STAFF_V1,
    player_report::CAPABILITY_PLAYER_REPORT_V1,
    staff_tools::CAPABILITY_STAFF_TOOLS_V1,
];

const REPORT_RECEIPT: &[u8] = &[8, 1, 16, 1, 24, 0];
const STAFF_RESULT: &[u8] = &[
    10, 42, 8, 1, 16, 3, 26, 32, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 32, 0, 40, 1,
];

#[test]
fn native_report_staff_and_analyser_feedback_clear_after_confirmed_logout() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(scenario())
        })?
        .join()
        .map_err(|_| "S12 client scenario panicked")?
}

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn until(mut condition: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

async fn scenario() -> Result<(), Error> {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let server = tokio::spawn(peer(server));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"s12-feedback-fixture",
            client_build_id: "s12-native",
            supported_capabilities: CAPS,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    until(|| {
        link.player_report_panel().selected
            && link.staff_panel().selected
            && link.analyser_panel().selected
    })
    .await?;

    link.player_report_open();
    link.player_report_edit(0, "3".into());
    link.player_report_edit(4, "The depot chest closed by itself.".into());
    link.player_report_request(Intent::Bug);
    until(|| link.player_report_panel().summary == "Report #1 queued").await?;
    let report = link.player_report_panel();
    assert_eq!(report.feedback, "Report accepted");
    assert!(!report.pending);

    link.staff_open();
    for (index, value) in ["operator", "fixture-action", "0102"]
        .into_iter()
        .enumerate()
    {
        link.staff_edit(index, value.into());
    }
    link.staff_submit(false);
    until(|| link.staff_panel().feedback == "Audited action confirmed").await?;
    let staff = link.staff_panel();
    assert!(
        staff
            .summary
            .starts_with("Control sequence 3; mute until 0 ms")
    );
    assert!(!staff.pending);
    assert!(staff.fields.iter().all(String::is_empty));

    until(|| link.analyser_panel().kills == 1).await?;
    let hunt = link.analyser_panel();
    assert_eq!((hunt.raw_xp, hunt.gained_xp), (7, 9));

    link.request_logout();
    tokio::time::timeout(Duration::from_secs(5), task).await??;
    tokio::time::timeout(Duration::from_secs(5), server).await???;
    let report = link.player_report_panel();
    assert!(!report.selected && !report.pending);
    assert!(report.summary.is_empty());
    let staff = link.staff_panel();
    assert!(!staff.selected && !staff.pending);
    assert!(staff.summary.is_empty());
    let hunt = link.analyser_panel();
    assert!(!hunt.selected);
    assert_eq!((hunt.kills, hunt.raw_xp, hunt.gained_xp), (0, 0, 0));
    Ok(())
}

async fn peer(mut stream: DuplexStream) -> Result<(), Error> {
    read_frame(&mut stream).await?;
    write_frame(
        &mut stream,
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
                floor: 7,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        40,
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
                domain_id: analyser::STATE_DOMAIN_ACTOR_ANALYSER,
                revision: 1,
                snapshot_type: analyser::SNAPSHOT_TYPE_ANALYSER_V1,
                payload: &[],
            },
        ],
    )? {
        write_frame(&mut stream, &frame).await?;
    }

    let frame = read_frame(&mut stream).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type),
        (1, player_report::COMMAND_TYPE_PLAYER_REPORT)
    );
    let report = player_report::decode_player_report_request(command.payload)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        (report.kind, report.category, report.comment.as_str()),
        (
            player_report::KIND_BUG,
            3,
            "The depot chest closed by itself."
        )
    );
    write_frame(
        &mut stream,
        &wire::encode_command_result(1, 41, 1, wire::CommandStatus::Accepted, REPORT_RECEIPT)?,
    )
    .await?;

    let frame = read_frame(&mut stream).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type),
        (2, staff_tools::COMMAND_TYPE_STAFF_TOOLS_REQUEST)
    );
    let staff = staff::decode_envelope(command.payload)?;
    assert_eq!(
        (
            staff.principal.as_str(),
            staff.canonical.as_slice(),
            staff.signature.as_slice()
        ),
        ("operator", b"fixture-action".as_slice(), &[1, 2][..])
    );
    write_frame(
        &mut stream,
        &wire::encode_command_result(1, 42, 2, wire::CommandStatus::Accepted, STAFF_RESULT)?,
    )
    .await?;

    let facts = analyser::encode_analyser_facts(&[
        analyser::AnalyserFact::Kill { race: None },
        analyser::AnalyserFact::Experience { raw: 7, gained: 9 },
    ])
    .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut stream,
        &wire::encode_state_delta(
            1,
            43,
            analyser::STATE_DOMAIN_ACTOR_ANALYSER,
            1,
            2,
            analyser::DELTA_TYPE_ANALYSER_FACTS_V1,
            &facts,
        )?,
    )
    .await?;

    let frame = read_frame(&mut stream).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type),
        (3, logout::COMMAND_TYPE_LOGOUT_INTENT)
    );
    assert!(command.payload.is_empty());
    let payload = logout::encode_logout_result(logout::LogoutResult::Accepted)
        .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut stream,
        &wire::encode_command_result(1, 44, 3, wire::CommandStatus::Accepted, &payload)?,
    )
    .await?;
    Ok(())
}
