//! In-memory peer for the existing inspection command contract, with two admitted sessions.
use super::*;
use oteryn_protocol_oteryn::{
    self as wire, DomainSnapshot, entity_names::EntityDisplayName,
    world_spatial_entities as spatial,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::{io::DuplexStream, task::JoinHandle};

pub(super) const DEADLINE: Duration = Duration::from_secs(10);
const CAPS: &[u32] = &[
    wire::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    wire::inspection::CAPABILITY_INSPECTION_V1,
    wire::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
];

pub(super) fn player(
    id: u8,
    name: &str,
    x: i32,
) -> Result<spatial::WorldSpatialEntity, Box<dyn std::error::Error>> {
    Ok(spatial::WorldSpatialEntity {
        entity: spatial::EntityRef {
            identity: identity(id),
            generation: 1,
        },
        kind: spatial::EntityKind::Player,
        position: oteryn_session::ActorPosition {
            x,
            y: 100,
            floor: 7,
        },
        detail: spatial::EntityDetail::Actor {
            direction: oteryn_session::StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
        motion: None,
        display_name: Some(EntityDisplayName::new(name).map_err(|error| format!("{error:?}"))?),
    })
}

fn identity(id: u8) -> [u8; 16] {
    let mut identity = [id; 16];
    identity[6] = 0x70;
    identity[8] = 0x80;
    identity
}

pub(super) async fn connect(
    own: &spatial::WorldSpatialEntity,
    other: &spatial::WorldSpatialEntity,
) -> Result<(App, PlayLink, Peer), Box<dyn std::error::Error>> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, served) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&own.entity.identity)?,
                admission_material: b"inspection test",
                client_build_id: "inspection-consent-test",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        ),
        join(&mut peer, own, other),
    );
    served?;
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    let session = session?;
    let entities = session.world_entities().ok_or("inspection entities")?;
    let position = session.join_snapshot().world_spatial.actor_position;
    let mut view = PlayView::new(
        oteryn_renderer::TileCoord::new(position.x, position.y),
        position.floor,
        &[],
    )?
    .with_entities(entities.others().copied().collect())?;
    view.set_own_identity(*entities.own_identity());
    let mut app = app_with_play(&link, view)?;
    let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
    while !link.inspection_panel().selected {
        tokio::task::yield_now().await;
    }
    // Apply the normal admission mailbox before accepting any world input.
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("inspection play view")?
        .view
        .tick(&link)
        .map_err(|error| format!("{error:?}"))?;
    Ok((
        app,
        link,
        Peer {
            stream: peer,
            actor: own.entity,
            other: other.entity,
            task,
        },
    ))
}

async fn join(
    peer: &mut DuplexStream,
    own: &spatial::WorldSpatialEntity,
    other: &spatial::WorldSpatialEntity,
) -> TestResult {
    read_frame(peer).await?;
    let spatial = spatial::encode_world_spatial_entities_snapshot_with_fields(
        &spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: own.position,
            own_identity: own.entity.identity,
            entities: vec![*own, *other],
        },
        spatial::EntityFields::selected(CAPS),
        &spatial::EntityLights::new(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&own.entity.identity)?,
            world_id: wire::WorldId::decode(&identity(3))?,
            channel_id: wire::ChannelId::decode(&identity(4))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            DomainSnapshot {
                domain_id: wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: wire::world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Consent {
    pending: Option<(spatial::EntityRef, spatial::EntityRef)>,
    grant: Option<(spatial::EntityRef, spatial::EntityRef)>,
}

pub(super) struct Peer {
    stream: DuplexStream,
    actor: spatial::EntityRef,
    other: spatial::EntityRef,
    task: JoinHandle<()>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Peer {
    pub(super) async fn exchange(
        &mut self,
        consent: &mut Consent,
        expected: Request,
    ) -> TestResult {
        let frame = read_frame(&mut self.stream).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            command.command_type,
            wire::inspection::COMMAND_TYPE_INSPECTION
        );
        let request = wire::inspection::decode_request(command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(request, expected);
        let reply = match request {
            Request::Player(target) if target == self.other => {
                if consent.grant == Some((self.actor, target)) {
                    reply("Bea's sword")
                } else {
                    Reply::refused(6)
                }
            }
            Request::Permission {
                action: 1,
                target: Some(target),
            } if target == self.other => {
                consent.pending = Some((self.actor, target));
                Reply::refused(7)
            }
            Request::Permission {
                action: 6,
                target: None,
            } => {
                let mut reply = Reply::refused(8);
                if let Some((requester, recipient)) = consent.pending
                    && recipient == self.actor
                {
                    reply.requests.push(requester);
                }
                reply
            }
            Request::Permission {
                action: 2,
                target: Some(target),
            } if consent.pending == Some((target, self.actor)) => {
                consent.grant = consent.pending.take();
                Reply::refused(8)
            }
            _ => return Err(format!("unexpected inspection command: {request:?}").into()),
        };
        let payload = encode_reply(&reply).map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut self.stream,
            &wire::encode_command_result(
                1,
                command.command_id,
                command.command_id,
                wire::CommandStatus::Accepted,
                &payload,
            )?,
        )
        .await?;
        Ok(())
    }
}

pub(super) async fn settle(app: &mut App, link: &PlayLink) {
    while link.inspection_panel().pending {
        tokio::task::yield_now().await;
    }
    app.update();
}
