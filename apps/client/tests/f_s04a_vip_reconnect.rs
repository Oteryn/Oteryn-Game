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
    let original = r#"{"consents":[],"entries":[{"confirmed":true,"description":"","entry":1,"groups":[4],"icon":0,"name":"Alice","notify":false}],"groups":[{"group":4,"name":"Guild"}],"next_entry":0,"shown":true}"#;
    let quiet_presence = presence_payload(presence::Status::Online, false)?;
    let initial = query(
        &mut session,
        &mut server,
        &mut panel,
        1,
        1,
        1,
        original,
        &quiet_presence,
    )
    .await?;
    let names = ChannelNames::from([(ID, "Lobby".into())]);
    assert_eq!(
        vip_entry_text(&names, &initial.entries[0]),
        "Alice — Online — Lobby"
    );
    assert!(presence_notices(&names, &presence::PresenceBatch::default(), &initial).is_empty());
    let before: serde_json::Value =
        serde_json::from_str(panel.view.as_deref().ok_or("first VIP view")?)?;
    assert_eq!(
        before["groups"],
        serde_json::json!([{"group": 4, "name": "Guild"}])
    );
    assert_eq!(before["entries"][0]["notify"], false);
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
    let renamed = r#"{"consents":[],"entries":[{"confirmed":true,"description":"","entry":1,"groups":[4],"icon":0,"name":"Alice","notify":true}],"groups":[{"group":4,"name":"Raids"}],"next_entry":0,"shown":true}"#;
    let hidden_presence = presence_payload(presence::Status::Offline, false)?;
    let hidden = query(
        &mut session,
        &mut server,
        &mut panel,
        2,
        2,
        3,
        renamed,
        &hidden_presence,
    )
    .await?;
    let projected: serde_json::Value =
        serde_json::from_str(panel.view.as_deref().ok_or("VIP view")?)?;
    assert_eq!(
        projected["groups"],
        serde_json::json!([{"group": 4, "name": "Raids"}])
    );
    assert_eq!(projected["entries"][0]["notify"], true);
    assert_eq!(projected["entries"][0]["groups"], serde_json::json!([4]));
    assert_eq!(
        vip_entry_text(&names, &hidden.entries[0]),
        "Alice — Offline"
    );
    assert!(presence_notices(&names, &initial, &hidden).is_empty());
    let login_presence = presence_payload(presence::Status::Online, true)?;
    let login = query(
        &mut session,
        &mut server,
        &mut panel,
        2,
        3,
        5,
        renamed,
        &login_presence,
    )
    .await?;
    assert_eq!(
        presence_notices(&names, &hidden, &login),
        ["Alice has logged in on channel Lobby."]
    );
    tokio::time::advance(Duration::from_millis(u64::from(presence::CONFIRMED_FOR_MS))).await;
    let expired = session.vip_presence().ok_or("expired VIP observation")?;
    assert_eq!(
        vip_entry_text(&names, &expired.entries[0]),
        "Alice — Unconfirmed"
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

fn presence_payload(status: presence::Status, announce: bool) -> TestResult<Vec<u8>> {
    let online = status == presence::Status::Online;
    presence::encode(&presence::PresenceBatch {
        entries: vec![presence::PresenceEntry {
            channel: online.then_some(ID),
            entry: 1,
            name: "Alice".into(),
            status,
            announce,
            confirmed_for_ms: if online {
                presence::CONFIRMED_FOR_MS
            } else {
                0
            },
        }],
    })
    .map_err(|error| format!("{error:?}").into())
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
    view: &str,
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
            let view =
                vip::encode_result(1, id, 0, 0, view).map_err(|error| format!("{error:?}"))?;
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
                &view,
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
