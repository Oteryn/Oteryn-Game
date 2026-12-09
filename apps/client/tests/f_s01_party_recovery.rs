use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_client_runtime::party::{PartyCommand, send};
use oteryn_client_ui::party::Intent;
use oteryn_protocol_oteryn::{
    self as wire, CharacterId, CommandStatus, DomainSnapshot, GameSessionId, MessageType,
    party::{self, PartyDisposition, PartyIntent},
    party_skull::{self, PartyIcon},
    world_spatial::ActorPosition,
    world_spatial_entities::{self as spatial, DeltaSidecar},
};
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestError = Box<dyn std::error::Error + Send + Sync>;
type TestResult<T = ()> = Result<T, TestError>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[6, 42, 134];
const CONTENT: [u8; 32] = [17; 32];

// Party replies captured in the dispatch PostgreSQL lost-ack case with
// OTERYN_RECORD_F_S01. Accept and PassLeadership returned the same payload.
const INVITED: &[u8] = &[
    8, 1, 16, 0, 34, 35, 8, 133, 175, 152, 223, 170, 140, 173, 144, 91, 18, 15, 80, 97, 114, 116,
    121, 32, 80, 108, 97, 121, 101, 114, 32, 67, 105, 24, 0, 32, 134, 135, 231, 216, 6,
];
const ACCEPT: &[u8] = &[8, 1, 16, 0];
const JOINED: &[u8] = &[
    8, 1, 16, 0, 26, 31, 8, 212, 136, 132, 237, 226, 140, 239, 185, 28, 18, 15, 80, 97, 114, 116,
    121, 32, 80, 108, 97, 121, 101, 114, 32, 67, 105, 24, 1, 32, 0, 26, 31, 8, 136, 165, 165, 144,
    251, 223, 203, 250, 91, 18, 15, 80, 97, 114, 116, 121, 32, 80, 108, 97, 121, 101, 114, 32, 67,
    106, 24, 0, 32, 0,
];
const PASSED: &[u8] = &[
    8, 1, 16, 1, 26, 31, 8, 212, 136, 132, 237, 226, 140, 239, 185, 28, 18, 15, 80, 97, 114, 116,
    121, 32, 80, 108, 97, 121, 101, 114, 32, 67, 105, 24, 0, 32, 0, 26, 31, 8, 136, 165, 165, 144,
    251, 223, 203, 250, 91, 18, 15, 80, 97, 114, 116, 121, 32, 80, 108, 97, 121, 101, 114, 32, 67,
    106, 24, 1, 32, 0,
];
const ICONS: &[u8] = &[
    10, 24, 10, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 16, 1,
    24, 7, 32, 2, 10, 24, 10, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25,
    168, 209, 16, 1, 24, 8, 32, 2, 10, 24, 10, 16, 125, 38, 179, 85, 61, 94, 42, 24, 192, 131, 137,
    13, 207, 33, 16, 242, 16, 1, 24, 0, 32, 0,
];

fn id(seed: u8) -> [u8; 16] {
    let mut id = [seed; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

async fn snapshot(
    peer: &mut DuplexStream,
    generation: u64,
    sequence: u64,
    icons: &[PartyIcon],
) -> TestResult {
    let position = ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let own = icons
        .iter()
        .find(|icon| icon.shield == 8)
        .ok_or("leader icon")?
        .entity;
    let snapshot = spatial::WorldSpatialEntitiesSnapshot {
        content_generation: CONTENT,
        actor_position: position,
        own_identity: own.identity,
        entities: icons
            .iter()
            .map(|icon| spatial::WorldSpatialEntity {
                entity: icon.entity,
                kind: spatial::EntityKind::Player,
                display_name: None,
                position,
                motion: None,
                detail: spatial::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            })
            .collect(),
    };
    let entities = spatial::encode_world_spatial_entities_snapshot(&snapshot).map_err(debug)?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).map_err(debug)?;
    for frame in wire::encode_single_chunk_snapshot(
        generation,
        1,
        sequence,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &entities,
            },
            DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn party_reply(
    peer: &mut DuplexStream,
    generation: u64,
    id: u64,
    expected: PartyCommand,
    payload: &[u8],
) -> TestResult {
    let frame = tokio::time::timeout(DEADLINE, read_frame(peer))
        .await
        .map_err(|_| format!("client did not send party command {id}"))??;
    let command = wire::decode_wire_envelope(&frame)?.client_command(generation)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (id, expected.kind, expected.payload.as_slice())
    );
    write_frame(
        peer,
        &wire::encode_command_result(generation, id, id, CommandStatus::Accepted, payload)?,
    )
    .await?;
    Ok(())
}

async fn wait_for(
    stage: &'static str,
    mut observed: impl FnMut() -> TestResult<bool>,
) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        while !observed()? {
            tokio::task::yield_now().await;
        }
        Ok(())
    })
    .await
    .map_err(|_| format!("timed out waiting for {stage}"))?
}

async fn play_recovered_party(
    session: Session<DuplexStream>,
    peer: &mut DuplexStream,
    icons: Vec<PartyIcon>,
    own_name: &str,
) -> TestResult {
    let roster = party::decode_party_result(PASSED).map_err(debug)?;
    let other = roster
        .members
        .iter()
        .position(|entry| !entry.leader)
        .ok_or("member")?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let mut preferences = view.preferences().clone();
    preferences.creature_bars = false;
    preferences.hud_marks_own = false;
    preferences.hud_marks_other = false;
    preferences.visible_panels.retain(|panel| panel != "battle");
    view.set_preferences(preferences)?;
    let (link, commands, outbox) = play_channel();
    link.party_own_character(own_name);
    let task = tokio::spawn(run_session(session, commands, outbox));
    wait_for("recovered scope to accept a party query", || {
        view.tick(&link).map_err(debug)?;
        if link.party_panel().selected && link.party_panel().pending.is_none() {
            link.party_request(Intent::Refresh);
        }
        Ok(link.party_panel().pending.is_some())
    })
    .await?;
    party_reply(peer, 2, 4, PartyCommand::query(), PASSED).await?;
    wait_for("recovered roster", || {
        view.tick(&link).map_err(debug)?;
        Ok(link.party_panel().state.as_ref() == Some(&roster))
    })
    .await?;
    let panel = link.party_panel();
    assert!(panel.is_leader());
    assert!(panel.state.ok_or("recovered roster")?.shared_xp_enabled);
    link.party_select_member(other);
    assert!(link.party_panel().can_manage_member());

    let position = ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let expected = icons.clone();
    let delta = spatial::encode_world_spatial_entities_sidecar_delta(
        CONTENT,
        position,
        &DeltaSidecar::PartyIcons(icons),
    )
    .map_err(debug)?;
    write_frame(peer, &wire::encode_state_delta(2, 5, 1, 1, 2, 2, &delta)?).await?;
    wait_for("recovered shields", || {
        view.tick(&link).map_err(debug)?;
        Ok(!link.party_skull_panel().icons.is_empty())
    })
    .await?;
    assert_eq!(link.party_skull_panel().icons, expected);
    assert_eq!(
        link.party_skull_panel()
            .icons
            .iter()
            .filter(|icon| icon.shield == 8)
            .count(),
        1
    );
    assert_eq!(
        link.party_skull_panel()
            .icons
            .iter()
            .filter(|icon| icon.shield == 7)
            .count(),
        1
    );

    drop(link);
    tokio::time::timeout(DEADLINE, task).await??;
    Ok(())
}

async fn scenario() -> TestResult {
    let game_session_id = GameSessionId::decode(&id(1))?;
    let icons = party_skull::decode_party_icons(ICONS).map_err(debug)?;
    let (client, mut peer) = tokio::io::duplex(65_536);
    let initial_peer = async {
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?.message_type(),
            MessageType::ClientBootstrap
        );
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id,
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
        snapshot(&mut peer, 1, 0, &icons).await
    };
    let admission = async {
        Ok::<_, TestError>(
            Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: CharacterId::decode(&id(4))?,
                    admission_material: b"fixture grant",
                    client_build_id: "s01-recorded",
                    supported_capabilities: CAPS,
                    deadline: DEADLINE,
                },
            )
            .await?,
        )
    };
    let (mut session, ()) = tokio::try_join!(admission, initial_peer)?;
    let query = PartyCommand::query();
    let (invited, ()) = tokio::try_join!(
        async { Ok::<_, TestError>(send(&mut session, &query).await?) },
        party_reply(&mut peer, 1, 1, query.clone(), INVITED),
    )?;
    let invited = party::decode_party_result(&invited.operation).map_err(debug)?;
    let [invitation] = invited.invitations.as_slice() else {
        return Err("expected one invitation".into());
    };
    let join = PartyCommand::intent(PartyIntent::Accept(invitation.handle)).map_err(debug)?;
    let replay_accept = async {
        party_reply(&mut peer, 1, 2, join.clone(), ACCEPT).await?;
        party_reply(&mut peer, 1, 3, PartyCommand::query(), JOINED).await
    };
    let (joined, ()) = tokio::try_join!(
        async { Ok::<_, TestError>(send(&mut session, &join).await?) },
        replay_accept,
    )?;
    assert_eq!(
        party::decode_party_result(&joined.operation)
            .map_err(debug)?
            .disposition,
        PartyDisposition::Ok
    );
    let roster = party::decode_party_result(joined.view.as_deref().ok_or("joined roster")?)
        .map_err(debug)?;
    assert_eq!(roster.members.len(), 2);
    assert!(roster.invitations.is_empty());

    assert!(
        roster
            .members
            .iter()
            .any(|member| member.leader && member.name == invitation.name)
    );
    let own = roster
        .members
        .iter()
        .find(|member| !member.leader)
        .ok_or("joined member")?;
    let previous = session.disconnect();
    drop(peer);
    let (client, mut peer) = tokio::io::duplex(65_536);
    let resume_peer = async {
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?.message_type(),
            MessageType::ClientResume
        );
        write_frame(
            &mut peer,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id,
                connection_generation: 2,
                current_server_sequence: 3,
                next_command_id: 4,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        snapshot(&mut peer, 2, 3, &icons).await
    };
    let recovery = async {
        Ok::<_, TestError>(
            Session::resume(
                client,
                previous,
                Recovery {
                    reconnect_material: b"fixture reconnect grant",
                    schema_revision: 1,
                    client_build_id: "s01-recorded",
                    deadline: DEADLINE,
                    appearance_items: None,
                },
            )
            .await?,
        )
    };
    let (resumed, ()) = tokio::try_join!(recovery, resume_peer)?;
    play_recovered_party(resumed, &mut peer, icons, &own.name).await
}

#[test]
fn recorded_invite_accept_and_leadership_pass_recover_party_controls_and_shared_shields()
-> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                tokio::time::timeout(DEADLINE * 2, scenario())
                    .await
                    .map_err(|_| "timed out replaying the recorded party session")?
            })
        })?
        .join()
        .map_err(|_| "S01 client connection thread panicked")??
}
