use super::*;
use crate::play::run_session;
use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::world_spatial_entities as spatial;

const CAPS: &[u32] = &[
    spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    wire::chat::CAPABILITY_CHAT_V1,
    wire::party::CAPABILITY_PARTY_V1,
    wire::team_finder::CAPABILITY_TEAM_FINDER_LEADER_V1,
    CAPABILITY_TEAM_FINDER_MEMBERS_V1,
];
const DEADLINE: Duration = Duration::from_secs(5);

#[test]
fn leader_row_has_no_decision_actions() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(async { tokio::time::timeout(DEADLINE, scenario()).await })
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Team Finder scenario thread panicked")??;
    Ok(())
}

async fn scenario() -> Result {
    let (client, mut peer) = tokio::io::duplex(64 << 10);
    let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    let (session, ()) = tokio::try_join!(
        async {
            Ok::<_, Box<dyn std::error::Error>>(
                Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: wire::CharacterId::decode(&id)?,
                        admission_material: b"team-finder-grant",
                        client_build_id: "team-finder-leader-row-test",
                        supported_capabilities: CAPS,
                        deadline: DEADLINE,
                    },
                )
                .await?,
            )
        },
        join_peer(&mut peer, &id),
    )?;
    let (mut app, commands, outbox) = fixture(false)?;
    let task = tokio::spawn(run_session(session, commands, outbox));
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    while !link.discovery_panel().teams.selected {
        assert!(!task.is_finished(), "session ended during initialization");
        tokio::task::yield_now().await;
    }
    link.discovery_open(CAPABILITY_TEAM_FINDER_MEMBERS_V1);
    app.update();

    let member = |handle, name: &str| Applicant {
        handle,
        name: name.into(),
        level: 50,
        vocation: 1,
        status: MemberStatus::Accepted,
    };
    click(&mut app, Kind::Applicants(false))?;
    assert!(team_panel(&app)?.applicants, "Manage tab was not activated");
    applicant_page(
        &mut peer,
        None,
        vec![member(5, "Leader"), member(6, "Ally")],
        Some(6),
    )
    .await?;
    project_page(&mut app, 5).await?;
    click(&mut app, Kind::Select(1))?;
    app.update();
    assert!(shown(&mut app, "> Ally"));
    assert_decisions_disabled(&mut app, false)?;

    click(&mut app, Kind::Select(0))?;
    app.update();
    assert!(shown(&mut app, "> Leader"));
    assert_decisions_disabled(&mut app, true)?;
    for action in [2, 3, 4] {
        click(&mut app, Kind::Decide(action))?;
    }

    // The next wire command must be pagination, even after all three activations.
    click(&mut app, Kind::Applicants(true))?;
    applicant_page(&mut peer, Some(6), vec![member(7, "Brave")], None).await?;
    project_page(&mut app, 7).await?;
    assert_decisions_disabled(&mut app, false)?;
    click(&mut app, Kind::Decide(3))?;
    let frame = tokio::time::timeout(DEADLINE / 2, read_frame(&mut peer))
        .await
        .map_err(|_| "accept command did not reach the peer")??;
    let sent = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(sent.command_type, COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION);
    assert_eq!(
        decode_leader_action(sent.payload).map_err(|error| format!("{error:?}"))?,
        LeaderAction::Accept { member: 7 }
    );
    task.abort();
    Ok(())
}

async fn join_peer(peer: &mut DuplexStream, id: &[u8; 16]) -> Result {
    let bootstrap = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&bootstrap)?;
    let bootstrap = envelope.client_bootstrap()?;
    assert_eq!(bootstrap.supported_capabilities, CAPS);
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(id)?,
        world_id: wire::WorldId::decode(id)?,
        channel_id: wire::ChannelId::decode(id)?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: CAPS,
    })?;
    write_frame(peer, &accepted).await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let spatial =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity: *id,
            entities: vec![spatial::WorldSpatialEntity {
                entity: spatial::EntityRef {
                    identity: *id,
                    generation: 1,
                },
                kind: spatial::EntityKind::Player,
                position,
                detail: spatial::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
                display_name: None,
                motion: None,
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let chat = wire::chat::encode_chat_rooms(wire::chat::ChatRoomSet::default());
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
            wire::DomainSnapshot {
                domain_id: wire::chat::STATE_DOMAIN_CHAT,
                revision: 1,
                snapshot_type: wire::chat::SNAPSHOT_TYPE_CHAT_V1,
                payload: &chat,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn applicant_page(
    peer: &mut DuplexStream,
    after: Option<u64>,
    members: Vec<Applicant>,
    next: Option<u64>,
) -> Result {
    let frame = tokio::time::timeout(DEADLINE / 2, read_frame(peer))
        .await
        .map_err(|_| format!("applicants query after {after:?} did not reach the peer"))??;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, COMMAND_TYPE_TEAM_FINDER_QUERY);
    assert_eq!(
        decode_query(command.payload).map_err(|error| format!("{error:?}"))?,
        TeamFinderQuery::Applicants { after }
    );
    let payload = encode_result(&TeamFinderResult::Applicants {
        listing: Some(advertised(10)),
        occupied_slots: 2,
        members,
        next,
    })
    .map_err(|error| format!("{error:?}"))?;
    let reply = wire::encode_command_result(
        1,
        command.command_id,
        command.command_id,
        wire::CommandStatus::Accepted,
        &payload,
    )?;
    write_frame(peer, &reply).await?;
    Ok(())
}

fn team_panel(app: &App) -> Result<Panel> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .discovery_panel()
        .teams)
}

async fn project_page(app: &mut App, handle: u64) -> Result {
    if tokio::time::timeout(DEADLINE / 2, async {
        loop {
            app.update();
            if app
                .world()
                .resource::<State>()
                .snapshot
                .as_ref()
                .is_some_and(|(_, panel, _)| panel.handle() == Some(handle))
            {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .is_err()
    {
        return Err(format!(
            "applicants page did not project handle {handle}: {:?}",
            team_panel(app)?
        )
        .into());
    }
    Ok(())
}

fn assert_decisions_disabled(app: &mut App, expected: bool) -> Result {
    let key = app.world().resource::<State>().key;
    let mut controls = app
        .world_mut()
        .query::<(&Control, Has<InteractionDisabled>)>();
    for action in [2, 3, 4] {
        let (_, disabled) = controls
            .iter(app.world())
            .find(|(control, _)| control.key == key && control.kind == Kind::Decide(action))
            .ok_or("decision control absent")?;
        assert_eq!(disabled, expected, "decision {action} disabled");
    }
    Ok(())
}
