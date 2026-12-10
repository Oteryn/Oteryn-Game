use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{
    self as wire,
    team_finder_members::{
        self as team, MemberAction, MemberStatus, TeamFinderQuery, TeamFinderResult,
    },
    zones_nologout::{SERVER_MESSAGES_EMPTY_SNAPSHOT, STATE_DOMAIN_SERVER_MESSAGES},
};
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPS: &[u32] = &[6, 7, 42, 92, 200, 232, 575];
const DEADLINE: Duration = Duration::from_secs(5);

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn snapshot(peer: &mut DuplexStream, generation: u64, sequence: u64) -> TestResult {
    use wire::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        WorldSpatialEntitiesSnapshot, WorldSpatialEntity, encode_world_spatial_entities_snapshot,
    };
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: [0x11; 32],
        actor_position: position,
        own_identity: id(4),
        entities: vec![WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity: id(4),
                generation: 1,
            },
            position,
            detail: EntityDetail::Actor {
                direction: oteryn_session::StepDirection::North,
                appearance_ref: 1,
                health_percent: 100,
            },
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        generation,
        1,
        sequence,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_SERVER_MESSAGES,
                revision: 1,
                snapshot_type: 1,
                payload: SERVER_MESSAGES_EMPTY_SNAPSHOT,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn admit_then_resume() -> TestResult<(Session<DuplexStream>, DuplexStream)> {
    let session = wire::GameSessionId::decode(&id(1))?;
    let (client, mut peer) = tokio::io::duplex(65_536);
    let admission = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"s14b-client-fixture",
            client_build_id: "s14b-client-fixture",
            supported_capabilities: CAPS,
            deadline: DEADLINE,
        },
    );
    let accept = async {
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?.message_type(),
            wire::MessageType::ClientBootstrap
        );
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: session,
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
        snapshot(&mut peer, 1, 1).await
    };
    let (accepted, fresh) = tokio::join!(accept, admission);
    accepted?;
    let previous = fresh?.disconnect();

    let (client, mut peer) = tokio::io::duplex(65_536);
    let resume = Session::resume(
        client,
        previous,
        Recovery {
            reconnect_material: b"s14b-resume-fixture",
            appearance_items: None,
            schema_revision: 1,
            client_build_id: "s14b-client-fixture",
            deadline: DEADLINE,
        },
    );
    let accept = async {
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?.message_type(),
            wire::MessageType::ClientResume
        );
        write_frame(
            &mut peer,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: session,
                connection_generation: 2,
                current_server_sequence: 2,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        snapshot(&mut peer, 2, 2).await
    };
    let (accepted, resumed) = tokio::join!(accept, resume);
    accepted?;
    Ok((resumed?, peer))
}

async fn wait_for(mut condition: impl FnMut() -> bool) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

async fn reply(
    peer: &mut DuplexStream,
    command_id: u64,
    kind: u32,
    expected: &[u8],
    sequence: u64,
    result: &[u8],
) -> TestResult {
    let frame = tokio::time::timeout(DEADLINE, read_frame(peer)).await??;
    let env = wire::decode_wire_envelope(&frame)?;
    let command = env.client_command(2)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (command_id, kind, expected)
    );
    write_frame(
        peer,
        &wire::encode_command_result(
            2,
            sequence,
            command_id,
            wire::CommandStatus::Accepted,
            result,
        )?,
    )
    .await?;
    Ok(())
}

fn set_filter(link: &PlayLink, level: u16, vocation_mask: u8) {
    let mut fields = vec![String::new(); 15];
    fields[11] = level.to_string();
    fields[12] = vocation_mask.to_string();
    fields[13] = "1".into();
    fields[14] = "1".into();
    assert!(link.discovery_action(232, 11, &fields, 0));
}

#[test]
fn f_s14b_resumed_client_uses_next_cursor_and_refreshes_cancelled_application_with_notice()
-> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (session, mut peer) = admit_then_resume().await?;
                    let mut view = PlayView::from_join(session.join_snapshot())?;
                    let (link, commands, outbox) = play_channel();
                    let task = tokio::spawn(run_session(session, commands, outbox));
                    wait_for(|| link.discovery_panel().teams.selected).await?;

                    let page =
                        team::decode_result(PENDING_PAGE).map_err(|error| format!("{error:?}"))?;
                    let TeamFinderResult::Browse {
                        listings,
                        next: None,
                    } = page
                    else {
                        return Err("recorded final page shape".into());
                    };
                    assert_eq!(listings.len(), 1);
                    let row = &listings[0];
                    assert_eq!(row.name, LEADER_NAME);
                    assert_eq!(row.leader_handle, LEADER_HANDLE);
                    assert_eq!(row.status, MemberStatus::Pending);
                    let mut previous = row.clone();
                    previous.leader_handle = CURSOR;
                    previous.name = "Previous leader".into();
                    previous.status = MemberStatus::None;
                    let first = team::encode_result(&TeamFinderResult::Browse {
                        listings: vec![previous],
                        next: Some(CURSOR),
                    })
                    .map_err(|error| format!("{error:?}"))?;
                    let browse = team::encode_query(TeamFinderQuery::Browse { after: None })
                        .map_err(|error| format!("{error:?}"))?;
                    let next = team::encode_query(TeamFinderQuery::Browse {
                        after: Some(CURSOR),
                    })
                    .map_err(|error| format!("{error:?}"))?;

                    assert!(link.team_finder_browse(false, false));
                    reply(&mut peer, 1, 444, &browse, 3, &first).await?;
                    wait_for(|| link.discovery_panel().teams.result.is_some()).await?;
                    assert_eq!(link.discovery_panel().teams.next(), Some(CURSOR));
                    assert!(link.team_finder_browse(false, true));
                    reply(&mut peer, 2, 444, &next, 4, PENDING_PAGE).await?;
                    wait_for(|| link.discovery_panel().teams.result.is_some()).await?;
                    let panel = link.discovery_panel().teams;
                    assert_eq!(panel.handle(), Some(row.leader_handle));
                    assert_eq!(panel.next(), None);
                    assert_eq!(
                        panel.result,
                        Some(TeamFinderResult::Browse {
                            listings: listings.clone(),
                            next: None
                        })
                    );
                    assert!(!link.team_finder_member(false));

                    // Crystal 201189f8 protocolgame.cpp:2845-2847 sends the level
                    // range and vocation mask. Team Finder members v1 filters them client-side.
                    set_filter(&link, row.listing.min_level - 1, row.listing.vocation_mask);
                    assert!(link.discovery_panel().teams.visible_indices().is_empty());
                    set_filter(&link, row.listing.max_level, 1);
                    assert!(link.discovery_panel().teams.visible_indices().is_empty());
                    for level in [row.listing.min_level, row.listing.max_level] {
                        set_filter(&link, level, row.listing.vocation_mask);
                        assert_eq!(link.discovery_panel().teams.visible_indices(), [0]);
                    }

                    let cancel = team::encode_member_action(MemberAction::Cancel {
                        leader: row.leader_handle,
                    })
                    .map_err(|error| format!("{error:?}"))?;
                    assert!(link.team_finder_member(true));
                    reply(&mut peer, 3, 445, &cancel, 5, &[]).await?;
                    wait_for(|| link.discovery_panel().teams.pending.is_none()).await?;
                    assert!(link.discovery_panel().teams.result.is_none());
                    write_frame(
                        &mut peer,
                        &wire::encode_state_delta(
                            2,
                            6,
                            STATE_DOMAIN_SERVER_MESSAGES,
                            1,
                            2,
                            1,
                            CANCEL_NOTICE,
                        )?,
                    )
                    .await?;
                    tokio::time::timeout(DEADLINE, async {
                        loop {
                            view.tick(&link).map_err(|error| format!("{error:?}"))?;
                            if let Some(message) = view.server_messages().next() {
                                assert_eq!(
                                    message.value,
                                    oteryn_session::ServerMessage::StatusText(
                                        "Your request to join the team was withdrawn.".into(),
                                    )
                                );
                                return Ok::<_, String>(());
                            }
                            tokio::task::yield_now().await;
                        }
                    })
                    .await??;

                    assert!(link.team_finder_browse(false, false));
                    reply(&mut peer, 4, 444, &browse, 7, &first).await?;
                    wait_for(|| link.discovery_panel().teams.result.is_some()).await?;
                    assert!(link.team_finder_browse(false, true));
                    reply(&mut peer, 5, 444, &next, 8, CANCELLED_PAGE).await?;
                    wait_for(|| link.discovery_panel().teams.result.is_some()).await?;
                    let panel = link.discovery_panel().teams;
                    let mut cancelled = row.clone();
                    cancelled.status = MemberStatus::None;
                    assert_eq!(panel.handle(), Some(row.leader_handle));
                    assert_eq!(panel.next(), None);
                    assert_eq!(
                        panel.result,
                        Some(TeamFinderResult::Browse {
                            listings: vec![cancelled],
                            next: None
                        })
                    );
                    drop(link);
                    tokio::time::timeout(DEADLINE, task).await??;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "S14b client scenario panicked")?
}

// Next-page payloads and continuation captured from f_s14b_browse_cursor_pages_in_character_order_and_expires_previous_handles.
const CURSOR: u64 = 1746328553754301588;
const LEADER_HANDLE: u64 = 1333759343214425468;
const LEADER_NAME: &str = "Party Player Gx";
const PENDING_PAGE: &[u8] = &[
    8, 1, 18, 52, 8, 252, 234, 157, 225, 229, 225, 157, 193, 18, 18, 15, 80, 97, 114, 116, 121, 32,
    80, 108, 97, 121, 101, 114, 32, 71, 120, 26, 19, 8, 100, 16, 120, 24, 8, 32, 4, 40, 3, 48, 0,
    56, 179, 1, 64, 1, 72, 1, 32, 1, 40, 1,
];
const CANCELLED_PAGE: &[u8] = &[
    8, 1, 18, 52, 8, 252, 234, 157, 225, 229, 225, 157, 193, 18, 18, 15, 80, 97, 114, 116, 121, 32,
    80, 108, 97, 121, 101, 114, 32, 71, 120, 26, 19, 8, 100, 16, 120, 24, 8, 32, 4, 40, 3, 48, 0,
    56, 179, 1, 64, 1, 72, 1, 32, 1, 40, 0,
];
// Categorized notice captured from f_s14b_cancel_releases_pending_and_reapply_restores_status.
const CANCEL_NOTICE: &[u8] = &[
    18, 44, 89, 111, 117, 114, 32, 114, 101, 113, 117, 101, 115, 116, 32, 116, 111, 32, 106, 111,
    105, 110, 32, 116, 104, 101, 32, 116, 101, 97, 109, 32, 119, 97, 115, 32, 119, 105, 116, 104,
    100, 114, 97, 119, 110, 46, 48, 4,
];
