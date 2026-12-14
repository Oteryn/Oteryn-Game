use super::*;
use oteryn_client_runtime::party_skull;
use oteryn_session::{
    ActorPosition, Admission, CharacterId, EntityDetail, EntityDisplayName, EntityKind, Session,
    StepDirection, WorldSpatialEntity, read_frame, test_support::wire, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const TARGET: EntityRef = EntityRef {
    identity: [8; 16],
    generation: 3,
};
const CAPS: &[u32] = &[6, 42, 134, 592];

#[test]
fn gap_0592_party_invitation_revoke() -> Result {
    scenario(test)
}

#[test]
fn gap_0592_party_invitation_revoke_preserves_legacy_join_bytes() -> Result {
    scenario(legacy)
}

fn scenario<Fut: std::future::Future<Output = Result>>(
    test: impl (FnOnce() -> Fut) + Send + 'static,
) -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime
                .block_on(test())
                .map_err(|err| -> Error { err.to_string().into() })
        })?
        .join()
        .map_err(|_| "party revoke test thread failed")?
        .map_err(|err| -> Box<dyn std::error::Error> { err })
}

async fn legacy() -> Result {
    use oteryn_client_runtime::party::{PartyCommand, send};

    let caps = &CAPS[..3];
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
    joined.map_err(|err| -> Box<dyn std::error::Error> { err })?;
    let mut session = session?;
    let revoke = PartyCommand::intent(party::PartyIntent::Revoke(TARGET)).map_err(|_| "revoke")?;
    assert!(matches!(
        send(&mut session, &revoke).await,
        Err(oteryn_session::SessionError::CapabilityNotSelected { capability: 592 })
    ));
    let join = PartyCommand::intent(party::PartyIntent::Accept(3)).map_err(|_| "join")?;
    let reply = async {
        let view = party::encode_party_result(&state()).map_err(|_| "party view")?;
        for (sequence, kind, payload) in [
            (1, party::COMMAND_TYPE_PARTY_INTENT, &[8, 2, 32, 3][..]),
            (2, party::COMMAND_TYPE_PARTY_QUERY, &[][..]),
        ] {
            let frame = read_frame(&mut peer).await?;
            let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(request.command_type, kind);
            assert_eq!(request.payload, payload);
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence,
                    request.command_id,
                    wire::CommandStatus::Accepted,
                    &view,
                )?,
            )
            .await?;
        }
        Ok::<(), Error>(())
    };
    let (result, replied) = tokio::join!(send(&mut session, &join), reply);
    replied.map_err(|err| -> Box<dyn std::error::Error> { err })?;
    assert_eq!(result?.status, CommandStatus::Accepted);
    Ok(())
}

async fn test() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![
        WorldSpatialEntity {
            display_name: Some(EntityDisplayName::new("Invitee").map_err(|_| "name")?),
            ..target()
        },
    ])?;
    let (client, server) = tokio::io::duplex(64 * 1024);
    let peer = tokio::spawn(serve(server));
    let mut session = admit(client, CAPS).await?;

    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    outbox
        .bevy_party_run(&mut session, commands.try_recv()?)
        .await?;
    app.update();
    let revoke = revoke_button(&mut app)
        .ok_or("missing Revoke button for the server-projected outgoing invitation")?;
    app.world_mut().trigger(Activate { entity: revoke });
    let marker = commands.try_recv()?;
    let request = outbox
        .fixture_party_command(marker.clone())
        .ok_or("Party revoke marker")?;
    assert_eq!(request.kind, party::COMMAND_TYPE_PARTY_INTENT);
    assert_eq!(
        party::decode_party_intent(&request.payload).map_err(|_| "revoke intent")?,
        party::PartyIntent::Revoke(TARGET)
    );
    app.update();
    assert!(
        revoke_button(&mut app).is_some(),
        "keep the invitation until the server replies"
    );
    outbox.bevy_party_run(&mut session, marker).await?;
    app.update();
    assert!(revoke_button(&mut app).is_none());
    let panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .party_panel();
    assert_eq!(
        panel.state,
        Some(state()),
        "incoming invitations and members stay intact"
    );
    assert!(panel.pending.is_none());
    assert_eq!(
        panel.feedback,
        Some("The server confirmed the party request")
    );
    drop(session);
    peer.await?
        .map_err(|err| -> Box<dyn std::error::Error> { err })?;
    Ok(())
}

fn revoke_button(app: &mut App) -> Option<Entity> {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Revoke").then_some(parent.parent()))
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn admit(
    client: DuplexStream,
    caps: &[u32],
) -> std::result::Result<Session<DuplexStream>, oteryn_session::SessionError> {
    Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&id(4))?,
            admission_material: b"party-revoke-test",
            client_build_id: "party-revoke-test",
            supported_capabilities: caps,
            deadline: Duration::from_secs(3),
        },
    )
    .await
}

async fn join(peer: &mut DuplexStream, caps: &[u32]) -> std::result::Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?,
    )
    .await?;
    use wire::world_spatial_entities::*;
    let own = WorldSpatialEntity {
        entity: EntityRef {
            identity: id(4),
            generation: 1,
        },
        position: ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
        ..target()
    };
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: own.position,
            own_identity: own.entity.identity,
            entities: vec![own, target()],
        },
        EntityFields::selected(caps),
        &EntityLights::new(),
    )
    .map_err(|_| "spatial snapshot")?;
    let overlay =
        wire::world_object::encode_world_object_overlay_snapshot(&[]).map_err(|_| "overlay")?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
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
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn serve(mut peer: DuplexStream) -> std::result::Result<(), Error> {
    join(&mut peer, CAPS).await?;
    let mut revoked = false;
    for sequence in 1..=4 {
        let frame = read_frame(&mut peer).await?;
        let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        let response = match request.command_type {
            party::COMMAND_TYPE_PARTY_QUERY => {
                assert!(request.payload.is_empty());
                party::encode_party_result(&state()).map_err(|_| "party view")?
            }
            party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY => {
                assert!(request.payload.is_empty());
                party_skull::encode_party_icons(&[party_skull::PartyIcon {
                    entity: TARGET,
                    shield: if revoked { 0 } else { 2 },
                    skull: 0,
                }])
                .map_err(|_| "party icons")?
            }
            party::COMMAND_TYPE_PARTY_INTENT => {
                assert_eq!(
                    party::decode_party_intent(request.payload).map_err(|_| "wire intent")?,
                    party::PartyIntent::Revoke(TARGET)
                );
                revoked = true;
                party::encode_party_result(&party::PartyResult::refused(
                    party::PartyDisposition::Ok,
                ))
                .map_err(|_| "operation")?
            }
            _ => return Err("unexpected command".into()),
        };
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                sequence,
                request.command_id,
                wire::CommandStatus::Accepted,
                &response,
            )?,
        )
        .await?;
    }
    assert!(revoked);
    Ok(())
}

fn target() -> WorldSpatialEntity {
    WorldSpatialEntity {
        entity: TARGET,
        kind: EntityKind::Player,
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
        display_name: None,
        motion: None,
    }
}
