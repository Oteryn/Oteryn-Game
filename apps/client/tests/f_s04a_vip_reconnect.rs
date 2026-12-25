use oteryn_client_ui::{
    social_channel::{ChannelNames, presence_notices, vip_entry_text},
    vip::{Intent, VipPanel, VipResponse, apply_result, request, vip},
};
use oteryn_session::{
    Admission, CommandStatus, Recovery, Session, SessionEvent, read_frame, test_support::wire,
    write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::{
    chat, vip_presence as presence, world_object, world_spatial, world_spatial_entities as entities,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const ID: [u8; 16] = [1, 3, 4, 5, 6, 7, 0x70, 9, 0x80, 11, 12, 13, 14, 15, 16, 17];
const CAPS: &[u32] = &[6, 7, 40, 42, 43, 258, 513];
const DEADLINE: Duration = Duration::from_secs(3);

// Payloads captured from the dispatch PostgreSQL presence case using OTERYN_TEST_S04A_CAPTURE.
const GROUP_BEFORE_EDIT: &[u8] = &[
    8, 1, 16, 0, 24, 0, 32, 0, 42, 192, 1, 123, 34, 99, 111, 110, 115, 101, 110, 116, 95, 114, 101,
    118, 105, 115, 105, 111, 110, 34, 58, 48, 44, 34, 99, 111, 110, 115, 101, 110, 116, 115, 34,
    58, 91, 93, 44, 34, 101, 110, 116, 114, 105, 101, 115, 34, 58, 91, 123, 34, 99, 111, 110, 102,
    105, 114, 109, 101, 100, 34, 58, 116, 114, 117, 101, 44, 34, 100, 101, 115, 99, 114, 105, 112,
    116, 105, 111, 110, 34, 58, 34, 34, 44, 34, 101, 110, 116, 114, 121, 34, 58, 49, 44, 34, 103,
    114, 111, 117, 112, 115, 34, 58, 91, 49, 93, 44, 34, 105, 99, 111, 110, 34, 58, 48, 44, 34,
    110, 97, 109, 101, 34, 58, 34, 70, 105, 120, 116, 117, 114, 101, 32, 72, 101, 114, 111, 34, 44,
    34, 110, 111, 116, 105, 102, 121, 34, 58, 116, 114, 117, 101, 125, 93, 44, 34, 103, 114, 111,
    117, 112, 115, 34, 58, 91, 93, 44, 34, 110, 101, 120, 116, 95, 101, 110, 116, 114, 121, 34, 58,
    48, 44, 34, 115, 104, 111, 119, 110, 34, 58, 116, 114, 117, 101, 125,
];
const GROUP_AFTER_EDIT: &[u8] = &[
    8, 1, 16, 1, 24, 0, 32, 0, 42, 193, 1, 123, 34, 99, 111, 110, 115, 101, 110, 116, 95, 114, 101,
    118, 105, 115, 105, 111, 110, 34, 58, 48, 44, 34, 99, 111, 110, 115, 101, 110, 116, 115, 34,
    58, 91, 93, 44, 34, 101, 110, 116, 114, 105, 101, 115, 34, 58, 91, 123, 34, 99, 111, 110, 102,
    105, 114, 109, 101, 100, 34, 58, 116, 114, 117, 101, 44, 34, 100, 101, 115, 99, 114, 105, 112,
    116, 105, 111, 110, 34, 58, 34, 34, 44, 34, 101, 110, 116, 114, 121, 34, 58, 49, 44, 34, 103,
    114, 111, 117, 112, 115, 34, 58, 91, 51, 93, 44, 34, 105, 99, 111, 110, 34, 58, 48, 44, 34,
    110, 97, 109, 101, 34, 58, 34, 70, 105, 120, 116, 117, 114, 101, 32, 72, 101, 114, 111, 34, 44,
    34, 110, 111, 116, 105, 102, 121, 34, 58, 102, 97, 108, 115, 101, 125, 93, 44, 34, 103, 114,
    111, 117, 112, 115, 34, 58, 91, 93, 44, 34, 110, 101, 120, 116, 95, 101, 110, 116, 114, 121,
    34, 58, 48, 44, 34, 115, 104, 111, 119, 110, 34, 58, 116, 114, 117, 101, 125,
];
const GROUP_NOTIFY_ENABLED: &[u8] = &[
    8, 1, 16, 2, 24, 0, 32, 0, 42, 192, 1, 123, 34, 99, 111, 110, 115, 101, 110, 116, 95, 114, 101,
    118, 105, 115, 105, 111, 110, 34, 58, 48, 44, 34, 99, 111, 110, 115, 101, 110, 116, 115, 34,
    58, 91, 93, 44, 34, 101, 110, 116, 114, 105, 101, 115, 34, 58, 91, 123, 34, 99, 111, 110, 102,
    105, 114, 109, 101, 100, 34, 58, 116, 114, 117, 101, 44, 34, 100, 101, 115, 99, 114, 105, 112,
    116, 105, 111, 110, 34, 58, 34, 34, 44, 34, 101, 110, 116, 114, 121, 34, 58, 49, 44, 34, 103,
    114, 111, 117, 112, 115, 34, 58, 91, 51, 93, 44, 34, 105, 99, 111, 110, 34, 58, 48, 44, 34,
    110, 97, 109, 101, 34, 58, 34, 70, 105, 120, 116, 117, 114, 101, 32, 72, 101, 114, 111, 34, 44,
    34, 110, 111, 116, 105, 102, 121, 34, 58, 116, 114, 117, 101, 125, 93, 44, 34, 103, 114, 111,
    117, 112, 115, 34, 58, 91, 93, 44, 34, 110, 101, 120, 116, 95, 101, 110, 116, 114, 121, 34, 58,
    48, 44, 34, 115, 104, 111, 119, 110, 34, 58, 116, 114, 117, 101, 125,
];
const PRESENCE_ONLINE_QUIET: &[u8] = &[
    10, 23, 8, 1, 18, 12, 70, 105, 120, 116, 117, 114, 101, 32, 72, 101, 114, 111, 24, 2, 32, 0,
    40, 144, 78,
];
const PRESENCE_HIDDEN: &[u8] = &[
    10, 22, 8, 1, 18, 12, 70, 105, 120, 116, 117, 114, 101, 32, 72, 101, 114, 111, 24, 1, 32, 0,
    40, 0,
];
const PRESENCE_LOGIN: &[u8] = &[
    10, 23, 8, 1, 18, 12, 70, 105, 120, 116, 117, 114, 101, 32, 72, 101, 114, 111, 24, 2, 32, 1,
    40, 144, 78,
];

#[test]
fn vip_group_and_presence_replay_preserves_privacy_and_expires_after_resume() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(exercise())
        })?
        .join()
        .map_err(|_| "VIP reconnect client thread panicked")?
}

async fn exercise() -> TestResult {
    let (stream, mut server) = tokio::io::duplex(16 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&ID)?,
                admission_material: b"s04a-test-admission",
                client_build_id: "s04a-client",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        ),
        async {
            let bootstrap = read_frame(&mut server).await?;
            assert_eq!(
                wire::decode_wire_envelope(&bootstrap)?.message_type(),
                wire::MessageType::ClientBootstrap
            );
            let reply = wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&ID)?,
                world_id: wire::WorldId::decode(&ID)?,
                channel_id: wire::ChannelId::decode(&ID)?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?;
            write_frame(&mut server, &reply).await?;
            snapshot(&mut server, 1, 0).await
        },
    );
    joined?;
    let mut session = session?;
    let mut panel = VipPanel {
        selected: true,
        ..VipPanel::default()
    };
    let initial = query(
        &mut session,
        &mut server,
        &mut panel,
        1,
        1,
        1,
        GROUP_BEFORE_EDIT,
        PRESENCE_ONLINE_QUIET,
    )
    .await?;
    let names = ChannelNames::new();
    assert_eq!(
        vip_entry_text(&names, &initial.entries[0]),
        "Fixture Hero — Online — —"
    );
    assert!(presence_notices(&names, &presence::PresenceBatch::default(), &initial).is_empty());
    let before: serde_json::Value =
        serde_json::from_str(panel.view.as_deref().ok_or("first VIP view")?)?;
    assert_eq!(before["entries"][0]["groups"], serde_json::json!([1]));
    assert_eq!(before["entries"][0]["notify"], true);
    let continuity = session.disconnect();

    let (stream, mut server) = tokio::io::duplex(16 * 1024);
    let (resumed, joined) = tokio::join!(
        Session::resume(
            stream,
            continuity,
            Recovery {
                reconnect_material: b"s04a-test-recovery",
                schema_revision: 1,
                client_build_id: "s04a-client",
                deadline: DEADLINE,
                appearance_items: None,
            }
        ),
        async {
            let request = read_frame(&mut server).await?;
            assert_eq!(
                wire::decode_wire_envelope(&request)?.message_type(),
                wire::MessageType::ClientResume
            );
            let reply = wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&ID)?,
                connection_generation: 2,
                current_server_sequence: 2,
                next_command_id: 2,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?;
            write_frame(&mut server, &reply).await?;
            snapshot(&mut server, 2, 2).await
        },
    );
    joined?;
    let mut session = resumed?;
    assert!(session.vip_presence().is_none());
    let hidden = query(
        &mut session,
        &mut server,
        &mut panel,
        2,
        2,
        3,
        GROUP_AFTER_EDIT,
        PRESENCE_HIDDEN,
    )
    .await?;
    let projected: serde_json::Value =
        serde_json::from_str(panel.view.as_deref().ok_or("VIP view")?)?;
    assert_eq!(projected["entries"][0]["notify"], false);
    assert_eq!(projected["entries"][0]["groups"], serde_json::json!([3]));
    assert_eq!(
        vip_entry_text(&names, &hidden.entries[0]),
        "Fixture Hero — Offline"
    );
    assert!(presence_notices(&names, &initial, &hidden).is_empty());
    let login = query(
        &mut session,
        &mut server,
        &mut panel,
        2,
        3,
        5,
        GROUP_NOTIFY_ENABLED,
        PRESENCE_LOGIN,
    )
    .await?;
    let projected: serde_json::Value =
        serde_json::from_str(panel.view.as_deref().ok_or("VIP view")?)?;
    assert_eq!(projected["entries"][0]["notify"], true);
    assert_eq!(projected["entries"][0]["groups"], serde_json::json!([3]));
    assert_eq!(
        presence_notices(&names, &hidden, &login),
        ["Fixture Hero has logged in on channel —."]
    );
    tokio::time::advance(Duration::from_millis(u64::from(presence::CONFIRMED_FOR_MS))).await;
    let expired = session.vip_presence().ok_or("expired VIP observation")?;
    assert_eq!(
        vip_entry_text(&names, &expired.entries[0]),
        "Fixture Hero — Unconfirmed"
    );
    assert_eq!(
        (
            expired.entries[0].channel,
            expired.entries[0].confirmed_for_ms
        ),
        (None, 0)
    );
    assert!(presence_notices(&names, &login, &expired).is_empty());
    Ok(())
}

async fn snapshot(server: &mut DuplexStream, generation: u64, sequence: u64) -> TestResult {
    let position = world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let spatial =
        entities::encode_world_spatial_entities_snapshot(&entities::WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: ID,
            entities: vec![entities::WorldSpatialEntity {
                entity: entities::EntityRef {
                    identity: ID,
                    generation: 1,
                },
                kind: entities::EntityKind::Player,
                position,
                detail: entities::EntityDetail::Actor {
                    direction: world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(oteryn_session::SessionError::from)?;
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    let domains = [
        wire::DomainSnapshot {
            domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            revision: 1,
            snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            payload: &spatial,
        },
        wire::DomainSnapshot {
            domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            revision: 1,
            snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
            payload: &overlay,
        },
        wire::DomainSnapshot {
            domain_id: chat::STATE_DOMAIN_CHAT,
            revision: 1,
            snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
            payload: &rooms,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(generation, 1, sequence, &domains)? {
        write_frame(server, &frame).await?;
    }
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "Each value describes a field in the paired wire exchanges"
)]
async fn query(
    session: &mut Session<DuplexStream>,
    server: &mut DuplexStream,
    panel: &mut VipPanel,
    generation: u64,
    id: u64,
    sequence: u64,
    view: &[u8],
    presence: &[u8],
) -> TestResult<presence::PresenceBatch> {
    let input = request(panel, Intent::Query(0)).ok_or("VIP query intent")?;
    let base = if sequence == 5 { 2 } else { 1 };
    let (result, wire) = tokio::join!(
        session.gated_command(vip::CAPABILITY_VIP_V1, input.kind, &input.payload),
        async {
            let bytes = read_frame(server).await?;
            let command = wire::decode_wire_envelope(&bytes)?.client_command(generation)?;
            assert_eq!(
                (command.command_id, command.command_type),
                (id, vip::COMMAND_TYPE_VIP_QUERY)
            );
            let delta = wire::encode_state_delta(
                generation,
                sequence,
                chat::STATE_DOMAIN_CHAT,
                base,
                base + 1,
                presence::DELTA_TYPE_VIP_PRESENCE_V1,
                presence,
            )?;
            write_frame(server, &delta).await?;
            let reply = wire::encode_command_result(
                generation,
                sequence + 1,
                id,
                CommandStatus::Accepted,
                view,
            )?;
            write_frame(server, &reply).await?;
            Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
        },
    );
    wire?;
    let result = result?;
    apply_result(
        panel,
        &VipResponse {
            status: result.status,
            result: vip::decode_result(&result.payload).map_err(|error| format!("{error:?}"))?,
        },
    );
    session
        .take_events()
        .into_iter()
        .find_map(|event| match event {
            SessionEvent::VipPresence(delta) => Some(delta.value),
            _ => None,
        })
        .ok_or_else(|| "missing VIP presence event".into())
}
