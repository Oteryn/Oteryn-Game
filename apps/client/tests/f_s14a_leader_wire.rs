use oteryn_client::play::{PlayEnd, PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{self as wire, logout, team_finder};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPS: &[u32] = &[
    wire::chat::CAPABILITY_CHAT_V1,
    logout::CAPABILITY_LOGOUT_V1,
    wire::party::CAPABILITY_PARTY_V1,
    team_finder::CAPABILITY_TEAM_FINDER_LEADER_V1,
    wire::team_finder_members::CAPABILITY_TEAM_FINDER_MEMBERS_V1,
];
const DEADLINE: Duration = Duration::from_secs(10);

fn id(marker: u8) -> [u8; 16] {
    let mut value = [marker; 16];
    value[6] = 0x70;
    value[8] = 0x80;
    value
}

async fn admit(
    stream: DuplexStream,
    peer: &mut DuplexStream,
    session_marker: u8,
) -> TestResult<Session<DuplexStream>> {
    let server = async {
        let hello = read_frame(peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&hello)?.message_type(),
            wire::MessageType::ClientBootstrap
        );
        write_frame(
            peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id(session_marker))?,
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
            ],
        )? {
            write_frame(peer, &frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (server, session) = tokio::join!(
        server,
        Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"s14a-fixture",
                client_build_id: "s14a-leader-wire",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        )
    );
    server?;
    Ok(session?)
}

async fn accepts(
    peer: &mut DuplexStream,
    id: u64,
    kind: u32,
    command_payload: &[u8],
    reply: &[u8],
) -> TestResult {
    let frame = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (id, kind, command_payload)
    );
    write_frame(
        peer,
        &wire::encode_command_result(1, id + 1, id, wire::CommandStatus::Accepted, reply)?,
    )
    .await?;
    Ok(())
}

async fn wait_until(ready: impl Fn() -> bool) {
    while !ready() {
        tokio::task::yield_now().await;
    }
}

async fn publish(
    peer: &mut DuplexStream,
    link: &PlayLink,
    id: u64,
    fields: &[&str],
    listing: team_finder::LeaderListing,
) -> TestResult {
    assert!(
        link.team_finder_control(
            9,
            &fields
                .iter()
                .map(|text| (*text).to_owned())
                .collect::<Vec<_>>(),
            0
        )
    );
    let payload = team_finder::encode_upsert(listing).map_err(|error| format!("{error:?}"))?;
    accepts(
        peer,
        id,
        team_finder::COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT,
        &payload,
        &[],
    )
    .await?;
    wait_until(|| !link.discovery_panel().leader.pending).await;
    assert_eq!(link.discovery_panel().leader.confirmed, Some(listing));
    Ok(())
}

#[test]
fn f_s14a_applies_edit_and_remove_replies_and_does_not_readvertise_on_relog() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, edit_remove_and_relog()).await? })
        })?
        .join()
        .map_err(|_| "S14a client scenario thread panicked")?
}

async fn edit_remove_and_relog() -> TestResult {
    let (stream, mut peer) = tokio::io::duplex(65536);
    let session = admit(stream, &mut peer, 1).await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    wait_until(|| link.discovery_panel().leader.selected).await;
    let first = team_finder::LeaderListing {
        min_level: 10,
        max_level: 100,
        vocation_mask: 15,
        slots: 4,
        free_slots: 3,
        party_members_join: false,
        timestamp: 42,
        target: team_finder::TeamTarget::Boss(7),
    };
    publish(
        &mut peer,
        &link,
        1,
        &["10", "100", "15", "4", "3", "0", "1", "7", "0", "42"],
        first,
    )
    .await?;
    let edited = team_finder::LeaderListing {
        free_slots: 0,
        timestamp: 43,
        target: team_finder::TeamTarget::Quest(12),
        ..first
    };
    let fields = ["10", "100", "15", "4", "0", "0", "3", "12", "0", "43"];
    publish(&mut peer, &link, 2, &fields, edited).await?;
    assert!(link.team_finder_control(10, &[], 0));
    accepts(
        &mut peer,
        3,
        team_finder::COMMAND_TYPE_TEAM_FINDER_LEADER_REMOVE,
        &[],
        &[],
    )
    .await?;
    wait_until(|| !link.discovery_panel().leader.pending).await;
    assert_eq!(link.discovery_panel().leader.confirmed, None);

    publish(&mut peer, &link, 4, &fields, edited).await?;
    link.request_logout();
    accepts(
        &mut peer,
        5,
        logout::COMMAND_TYPE_LOGOUT_INTENT,
        &[],
        &logout::encode_logout_result(logout::LogoutResult::Accepted)
            .map_err(|error| format!("{error:?}"))?,
    )
    .await?;
    task.await?;
    assert_eq!(view.tick(&link), Err(PlayEnd::LoggedOut));

    let (stream, mut peer) = tokio::io::duplex(65536);
    let session = admit(stream, &mut peer, 5).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    wait_until(|| link.discovery_panel().leader.selected).await;
    assert!(link.team_finder_browse(true, false));
    let query = wire::team_finder_members::encode_query(
        wire::team_finder_members::TeamFinderQuery::Applicants { after: None },
    )
    .map_err(|error| format!("{error:?}"))?;
    let response = wire::team_finder_members::TeamFinderResult::Applicants {
        listing: None,
        occupied_slots: 0,
        members: vec![],
        next: None,
    };
    let payload = wire::team_finder_members::encode_result(&response)
        .map_err(|error| format!("{error:?}"))?;
    accepts(
        &mut peer,
        1,
        wire::team_finder_members::COMMAND_TYPE_TEAM_FINDER_QUERY,
        &query,
        &payload,
    )
    .await?;
    wait_until(|| link.discovery_panel().teams.result.is_some()).await;
    let fresh = link.discovery_panel();
    assert_eq!(fresh.teams.result, Some(response));
    assert_eq!(fresh.leader.confirmed, None);
    assert!(!fresh.leader.pending);
    drop(link);
    task.await?;
    Ok(())
}
