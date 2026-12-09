//! Replay party icon wire frames through the native session and party-skull panel.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::party_skull::Intent;
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::party_skull::{COMMAND_TYPE_PARTY_SKULL_QUERY, PartyIcon};
use oteryn_protocol_oteryn::world_spatial_entities as spatial;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPABILITIES: &[u32] = &[6, 42, 134];
const POSITION: wire::world_spatial::ActorPosition = wire::world_spatial::ActorPosition {
    x: 100,
    y: 200,
    floor: 7,
};
const ENTITY: spatial::EntityRef = spatial::EntityRef {
    identity: id(5),
    generation: 3,
};
const MEMBER: PartyIcon = PartyIcon {
    entity: ENTITY,
    shield: 3,
    skull: 2,
};
const LEADER: PartyIcon = PartyIcon {
    entity: ENTITY,
    shield: 4,
    skull: 3,
};

const fn id(marker: u8) -> [u8; 16] {
    let mut identity = [marker; 16];
    identity[6] = 0x70;
    identity[8] = 0x80;
    identity
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

async fn admit_peer(peer: &mut DuplexStream) -> TestResult {
    read_frame(peer).await?;
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&id(1))?,
        world_id: wire::WorldId::decode(&id(2))?,
        channel_id: wire::ChannelId::decode(&id(3))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: CAPABILITIES,
    })?;
    write_frame(peer, &accepted).await?;
    let entities =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: POSITION,
            own_identity: ENTITY.identity,
            entities: vec![spatial::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: spatial::EntityKind::Player,
                entity: ENTITY,
                position: POSITION,
                detail: spatial::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        })
        .map_err(debug)?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).map_err(debug)?;
    let domains = [
        wire::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 2,
            payload: &entities,
        },
        wire::DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn push_icons(peer: &mut DuplexStream, sequence: u64) -> TestResult {
    let mut payload =
        spatial::encode_world_spatial_entities_delta(&spatial::WorldSpatialEntitiesDelta {
            content_generation: [0x11; 32],
            actor_position: POSITION,
            enter: vec![],
            update: vec![],
            leave: vec![],
        })
        .map_err(debug)?;
    let icons = wire::party_skull::encode_party_icons(&[LEADER]).map_err(debug)?;
    payload.extend([0x32, u8::try_from(icons.len())?]);
    payload.extend(icons);
    let frame = wire::encode_state_delta(1, sequence, 1, 1, 2, 2, &payload)?;
    write_frame(peer, &frame).await?;
    Ok(())
}

async fn answer_query(peer: &mut DuplexStream, sequence: u64, icon: PartyIcon) -> TestResult {
    let frame = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let query = envelope.client_command(1)?;
    assert_eq!(query.command_id, 1);
    assert_eq!(query.command_type, COMMAND_TYPE_PARTY_SKULL_QUERY);
    assert!(query.payload.is_empty());
    let icons = wire::party_skull::encode_party_icons(&[icon]).map_err(debug)?;
    let reply = wire::encode_command_result(
        1,
        sequence,
        query.command_id,
        wire::CommandStatus::Accepted,
        &icons,
    )?;
    write_frame(peer, &reply).await?;
    Ok(())
}

async fn wait_for(
    link: &PlayLink,
    condition: impl Fn(&oteryn_client_ui::party_skull::Panel) -> bool,
) {
    while !condition(&link.party_skull_panel()) {
        tokio::task::yield_now().await;
    }
}

fn replay(push_first: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(10), async {
                    let (client, mut peer) = tokio::io::duplex(8192);
                    let (server, client) = tokio::join!(
                        admit_peer(&mut peer),
                        Session::admit(
                            client,
                            Admission {
                                appearance_items: None,
                                schema_revision: 1,
                                character_id: wire::CharacterId::decode(&id(4))?,
                                admission_material: b"s02-party-icon-replay",
                                client_build_id: "s02-party-icon-replay",
                                supported_capabilities: CAPABILITIES,
                                deadline: Duration::from_secs(5),
                            }
                        ),
                    );
                    server?;
                    let (link, commands, outbox) = play_channel();
                    let session = tokio::spawn(run_session(client?, commands, outbox));
                    wait_for(&link, |panel| panel.selected).await;
                    if push_first {
                        push_icons(&mut peer, 1).await?;
                        wait_for(&link, |panel| panel.icons == [LEADER]).await;
                        link.party_skull_request(Intent::Query);
                        answer_query(&mut peer, 2, LEADER).await?;
                        wait_for(&link, |panel| {
                            assert_eq!(panel.icons, [LEADER]);
                            !panel.pending
                        })
                        .await;
                    } else {
                        link.party_skull_request(Intent::Query);
                        answer_query(&mut peer, 1, MEMBER).await?;
                        wait_for(&link, |panel| !panel.pending).await;
                        assert_eq!(link.party_skull_panel().icons, [MEMBER]);
                        push_icons(&mut peer, 2).await?;
                        wait_for(&link, |panel| panel.icons == [LEADER]).await;
                    }
                    assert_eq!(link.party_skull_panel().icons, [LEADER]);
                    drop(peer);
                    session.await?;
                    TestResult::Ok(())
                })
                .await?
            })
        })?
        .join()
        .map_err(|_| "party icon replay thread panicked")?
}

#[test]
fn party_icon_push_replaces_the_visible_query_result() -> TestResult {
    replay(false)
}

#[test]
fn party_icon_query_preserves_the_already_pushed_visible_marks() -> TestResult {
    replay(true)
}
