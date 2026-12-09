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

// These payloads were captured from the composed dispatch PostgreSQL cases.
const REPORT_REQUEST: &[u8] = &[
    8, 1, 16, 0, 24, 0, 32, 0, 42, 0, 50, 41, 84, 104, 101, 32, 109, 97, 112, 32, 109, 97, 114,
    107, 101, 114, 32, 100, 111, 101, 115, 32, 110, 111, 116, 32, 109, 97, 116, 99, 104, 32, 116,
    104, 101, 32, 115, 116, 97, 105, 114, 115, 46, 56, 128, 250, 1, 64, 152, 242, 1, 72, 7,
];
const REPORT_RECEIPT: &[u8] = &[8, 1, 16, 1, 24, 0];
const STAFF_REQUEST: &[u8] = &[
    10, 8, 111, 112, 101, 114, 97, 116, 111, 114, 18, 136, 5, 123, 34, 97, 99, 116, 105, 111, 110,
    34, 58, 123, 34, 99, 104, 97, 114, 97, 99, 116, 101, 114, 95, 105, 100, 34, 58, 34, 54, 53, 48,
    50, 48, 51, 48, 52, 48, 53, 48, 54, 55, 48, 48, 56, 56, 48, 48, 97, 48, 98, 48, 99, 48, 100,
    48, 101, 48, 102, 54, 53, 34, 44, 34, 100, 117, 114, 97, 116, 105, 111, 110, 95, 109, 115, 34,
    58, 34, 54, 48, 48, 48, 48, 34, 44, 34, 107, 105, 110, 100, 34, 58, 34, 77, 85, 84, 69, 34,
    125, 44, 34, 97, 99, 116, 105, 118, 97, 116, 105, 111, 110, 95, 115, 104, 97, 50, 53, 54, 34,
    58, 34, 56, 97, 48, 99, 99, 56, 51, 56, 99, 51, 53, 51, 100, 102, 50, 49, 57, 99, 97, 52, 50,
    48, 97, 99, 100, 56, 99, 102, 49, 57, 98, 49, 50, 99, 102, 48, 53, 97, 54, 52, 49, 97, 98, 102,
    53, 49, 53, 102, 98, 102, 53, 50, 49, 102, 56, 52, 57, 100, 97, 54, 53, 57, 51, 52, 34, 44, 34,
    99, 104, 97, 110, 110, 101, 108, 95, 105, 100, 34, 58, 34, 50, 98, 48, 50, 48, 51, 48, 52, 48,
    53, 48, 54, 55, 48, 48, 56, 56, 48, 48, 97, 48, 98, 48, 99, 48, 100, 48, 101, 48, 102, 50, 98,
    34, 44, 34, 99, 111, 110, 116, 114, 111, 108, 95, 115, 101, 113, 34, 58, 34, 51, 34, 44, 34,
    101, 110, 118, 105, 114, 111, 110, 109, 101, 110, 116, 34, 58, 34, 103, 109, 45, 116, 101, 115,
    116, 34, 44, 34, 105, 115, 115, 117, 101, 100, 95, 97, 116, 34, 58, 34, 49, 55, 57, 54, 56, 52,
    53, 57, 56, 48, 57, 54, 50, 34, 44, 34, 105, 115, 115, 117, 101, 114, 95, 99, 104, 97, 114, 97,
    99, 116, 101, 114, 95, 105, 100, 34, 58, 34, 50, 57, 48, 50, 48, 51, 48, 52, 48, 53, 48, 54,
    55, 48, 48, 56, 56, 48, 48, 97, 48, 98, 48, 99, 48, 100, 48, 101, 48, 102, 50, 57, 34, 44, 34,
    111, 112, 101, 114, 97, 116, 105, 111, 110, 95, 105, 100, 34, 58, 34, 53, 99, 48, 50, 48, 51,
    48, 52, 48, 53, 48, 54, 55, 48, 48, 56, 56, 48, 48, 97, 48, 98, 48, 99, 48, 100, 48, 101, 48,
    102, 53, 99, 34, 44, 34, 112, 114, 101, 118, 105, 111, 117, 115, 95, 108, 105, 110, 107, 95,
    115, 104, 97, 50, 53, 54, 34, 58, 34, 102, 53, 101, 48, 48, 48, 48, 97, 54, 100, 98, 99, 97,
    48, 50, 57, 49, 99, 49, 101, 98, 101, 54, 99, 102, 54, 57, 48, 49, 50, 101, 48, 52, 100, 52,
    57, 57, 52, 52, 51, 99, 102, 53, 50, 50, 97, 50, 55, 48, 100, 98, 102, 101, 48, 102, 97, 97,
    98, 101, 48, 99, 48, 49, 48, 34, 44, 34, 114, 101, 97, 115, 111, 110, 34, 58, 34, 83, 85, 80,
    80, 79, 82, 84, 34, 44, 34, 114, 111, 115, 116, 101, 114, 95, 115, 104, 97, 50, 53, 54, 34, 58,
    34, 50, 101, 97, 55, 54, 100, 101, 100, 48, 54, 100, 57, 50, 100, 57, 48, 101, 97, 98, 53, 48,
    51, 98, 51, 54, 97, 50, 97, 53, 48, 98, 97, 49, 98, 99, 50, 56, 101, 57, 97, 102, 100, 101, 52,
    97, 98, 56, 49, 99, 98, 101, 100, 51, 55, 56, 97, 101, 50, 98, 102, 100, 99, 48, 49, 34, 44,
    34, 119, 111, 114, 108, 100, 95, 105, 100, 34, 58, 34, 50, 97, 48, 50, 48, 51, 48, 52, 48, 53,
    48, 54, 55, 48, 48, 56, 56, 48, 48, 97, 48, 98, 48, 99, 48, 100, 48, 101, 48, 102, 50, 97, 34,
    125, 26, 190, 2, 45, 45, 45, 45, 45, 66, 69, 71, 73, 78, 32, 83, 83, 72, 32, 83, 73, 71, 78,
    65, 84, 85, 82, 69, 45, 45, 45, 45, 45, 10, 85, 49, 78, 73, 85, 48, 108, 72, 65, 65, 65, 65,
    65, 81, 65, 65, 65, 68, 77, 65, 65, 65, 65, 76, 99, 51, 78, 111, 76, 87, 86, 107, 77, 106, 85,
    49, 77, 84, 107, 65, 65, 65, 65, 103, 83, 73, 90, 70, 69, 116, 87, 80, 112, 110, 119, 108, 106,
    57, 102, 80, 111, 98, 81, 55, 67, 115, 57, 70, 114, 99, 10, 53, 114, 117, 120, 89, 81, 101, 78,
    78, 99, 74, 72, 102, 54, 86, 55, 107, 65, 65, 65, 65, 86, 98, 51, 82, 108, 99, 110, 108, 117,
    76, 87, 57, 119, 99, 121, 49, 121, 90, 88, 70, 49, 90, 88, 78, 48, 76, 88, 89, 120, 65, 65, 65,
    65, 65, 65, 65, 65, 65, 65, 90, 122, 97, 71, 69, 49, 77, 84, 73, 65, 10, 65, 65, 66, 84, 65,
    65, 65, 65, 67, 51, 78, 122, 97, 67, 49, 108, 90, 68, 73, 49, 78, 84, 69, 53, 65, 65, 65, 65,
    81, 75, 70, 119, 98, 82, 52, 113, 72, 85, 50, 111, 53, 66, 109, 49, 106, 118, 114, 84, 71, 108,
    99, 78, 101, 51, 112, 116, 112, 81, 73, 76, 72, 82, 54, 55, 81, 53, 78, 117, 82, 55, 10, 47,
    66, 83, 90, 110, 121, 70, 121, 99, 74, 119, 88, 53, 48, 47, 66, 107, 81, 118, 98, 99, 116, 65,
    87, 73, 75, 73, 76, 52, 56, 78, 116, 102, 82, 115, 109, 117, 87, 51, 84, 49, 47, 76, 119, 65,
    61, 10, 45, 45, 45, 45, 45, 69, 78, 68, 32, 83, 83, 72, 32, 83, 73, 71, 78, 65, 84, 85, 82, 69,
    45, 45, 45, 45, 45, 10,
];
const STAFF_RESULT: &[u8] = &[
    10, 42, 8, 1, 16, 3, 26, 32, 1, 94, 194, 33, 149, 36, 122, 65, 41, 108, 119, 164, 199, 67, 31,
    197, 183, 23, 43, 124, 9, 32, 78, 118, 122, 42, 20, 81, 179, 173, 96, 246, 32, 0, 40, 1, 18,
    22, 65, 117, 100, 105, 116, 101, 100, 32, 97, 99, 116, 105, 111, 110, 32, 97, 112, 112, 108,
    105, 101, 100,
];
const ANALYSER_DELTAS: &[&[u8]] = &[&[10, 2, 58, 0, 10, 6, 10, 4, 8, 7, 16, 9]];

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
    let report = player_report::decode_player_report_request(REPORT_REQUEST)
        .map_err(|error| format!("{error:?}"))?;
    link.player_report_edit(0, report.category.to_string());
    link.player_report_edit(
        3,
        format!("{},{},{}", report.map_x, report.map_y, report.map_floor),
    );
    link.player_report_edit(4, report.comment);
    link.player_report_request(Intent::Bug);
    until(|| !link.player_report_panel().pending).await?;
    let report = link.player_report_panel();
    assert_eq!(report.feedback, "Report accepted");
    assert_eq!(report.summary, "Report #1 queued");

    link.staff_open();
    let signed = staff::decode_envelope(STAFF_REQUEST)?;
    let signature: String = signed
        .signature
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    for (index, value) in [
        signed.principal,
        String::from_utf8(signed.canonical)?,
        signature,
    ]
    .into_iter()
    .enumerate()
    {
        link.staff_edit(index, value);
    }
    link.staff_submit(false);
    until(|| !link.staff_panel().pending).await?;
    let staff = link.staff_panel();
    assert!(
        staff
            .summary
            .starts_with("Control sequence 3; mute until 0 ms")
    );
    assert_eq!(staff.feedback, "Audited action confirmed");
    assert!(staff.fields.iter().all(String::is_empty));

    until(|| {
        let panel = link.analyser_panel();
        panel.kills == 1 && panel.raw_xp != 0
    })
    .await?;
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
    assert_eq!(command.payload, REPORT_REQUEST);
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
    assert_eq!(command.payload, STAFF_REQUEST);
    write_frame(
        &mut stream,
        &wire::encode_command_result(1, 42, 2, wire::CommandStatus::Accepted, STAFF_RESULT)?,
    )
    .await?;

    let mut sequence = 43;
    for (offset, facts) in ANALYSER_DELTAS.iter().enumerate() {
        let revision = u64::try_from(offset)? + 1;
        write_frame(
            &mut stream,
            &wire::encode_state_delta(
                1,
                sequence,
                analyser::STATE_DOMAIN_ACTOR_ANALYSER,
                revision,
                revision + 1,
                analyser::DELTA_TYPE_ANALYSER_FACTS_V1,
                facts,
            )?,
        )
        .await?;
        sequence += 1;
    }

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
        &wire::encode_command_result(1, sequence, 3, wire::CommandStatus::Accepted, &payload)?,
    )
    .await?;
    Ok(())
}
