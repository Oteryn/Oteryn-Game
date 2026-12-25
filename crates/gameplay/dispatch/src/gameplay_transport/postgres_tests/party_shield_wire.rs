//! Party shield sidecars through the admitted serve loop.
use crate::durability::DurabilityError;
use crate::foundation::{
    ChannelId, ExactActorRef, GameSessionId, MessageType, WorldId, decode_wire_envelope,
};
use crate::gameplay_transport::{
    capabilities::{PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, serve_admitted,
    },
    world_spatial::{
        ActorPosition, ChannelEntities, ChannelEntity, EntityLights, VisibleKind,
        WorldSpatialObservation,
    },
};
use oteryn_protocol_oteryn::{
    entity_names::EntityDisplayName,
    party_skull::PartyIcon,
    world_spatial::{STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection},
    world_spatial_entities::{
        EntityFields, EntityRef, decode_world_spatial_entities_delta_with_sidecar,
    },
};
use std::{cell::Cell, error::Error, future::Future, time::Duration};
use tokio::io::AsyncWriteExt;

const fn uuid_v7(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70 | (tag & 0x0f);
    bytes[8] = 0x80 | (tag & 0x3f);
    bytes
}

fn positioned() -> Result<AdmittedSession, Box<dyn Error>> {
    let world_id = WorldId::decode(&uuid_v7(0x33))?;
    let channel_id = ChannelId::decode(&uuid_v7(0x44))?;
    Ok(AdmittedSession {
        game_session_id: GameSessionId::decode(&uuid_v7(0x22))?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    })
}

fn run(test: impl Future<Output = Result<(), Box<dyn Error>>>) -> Result<(), Box<dyn Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(Box::pin(test))
}

struct ShieldAuthority {
    party_peer: Option<EntityRef>,
    party_shield: Cell<u8>,
    visibility_busy: Cell<bool>,
    party_updates: Option<tokio::sync::watch::Sender<()>>,
}

impl FreshAdmissionAuthority for ShieldAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: [0x5c; 32],
            actor_position: ActorPosition {
                x: 0,
                y: 0,
                floor: 0,
            },
        })
    }

    async fn observe_visible_entities(&self, actor: ExactActorRef) -> Option<ChannelEntities> {
        let own = self.observe(actor).await?;
        let observer = ChannelEntity {
            source_icons: Default::default(),
            motion: None,
            display_name: EntityDisplayName::new("Observer").ok(),
            health_percent: 100,
            direction: StepDirection::South,
            kind: VisibleKind::Player,
            identity: actor.placement_identity(),
            generation: 1,
            position: own.actor_position,
            revision: 0,
        };
        let mut entities = vec![observer];
        if let Some(peer) = self.party_peer {
            entities.push(ChannelEntity {
                identity: peer.identity,
                generation: peer.generation,
                position: ActorPosition {
                    x: 1,
                    ..own.actor_position
                },
                display_name: EntityDisplayName::new("Party Peer").ok(),
                ..observer
            });
        }
        Some(ChannelEntities {
            content_generation: own.content_generation,
            observer: observer.identity,
            entities,
            lights: EntityLights::new(),
            observed_at_ms: 0,
        })
    }

    async fn observe_named_visible_entities_result(
        &self,
        actor: ExactActorRef,
    ) -> Result<ChannelEntities, AdmissionRefusal> {
        if self.visibility_busy.get() {
            return Err(AdmissionRefusal::Unavailable);
        }
        self.observe_visible_entities(actor)
            .await
            .ok_or(AdmissionRefusal::Rejected)
    }

    async fn observe_party_icons(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        let actor = admitted.runtime_actor.ok_or(DurabilityError::Unavailable)?;
        Ok(vec![PartyIcon {
            entity: self.party_peer.unwrap_or(EntityRef {
                identity: actor.placement_identity(),
                generation: 1,
            }),
            shield: self.party_shield.get(),
            skull: 0,
        }])
    }

    fn party_icon_updates(&self, _: AdmittedSession) -> Option<tokio::sync::watch::Receiver<()>> {
        self.party_updates
            .as_ref()
            .map(|updates| updates.subscribe())
    }
}

#[test]
fn party_leader_shield_republishes_while_visibility_is_busy() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::world_spatial_entities::DeltaSidecar;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                tokio::time::pause();
                let entity = EntityRef {
                    identity: uuid_v7(0x66),
                    generation: 1,
                };
                let authority = ShieldAuthority {
                    party_peer: Some(entity),
                    party_shield: Cell::new(3),
                    visibility_busy: Cell::new(false),
                    party_updates: None,
                };
                let ids = [6, 42, 134, 286];
                let mut admitted = positioned()?;
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(PRODUCTION_OFFERED_CAPABILITIES, &ids)
                        .filter(|selected| selected.as_slice() == ids)
                        .ok_or("party shield capabilities")?;
                let fields = EntityFields::selected(&ids);
                let (mut server, mut client) = tokio::io::duplex(256 * 1024);
                let serving = serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS);
                let driving = async {
                    let observed = tokio::time::timeout(Duration::from_secs(3), async {
                        loop {
                            let frame =
                                crate::gameplay_transport::tcp_tls::read_frame(&mut client).await?;
                            let envelope = decode_wire_envelope(&frame)?;
                            if envelope.message_type() != MessageType::StateDelta {
                                continue;
                            }
                            let delta =
                                oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
                            if delta.domain_id != STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                                continue;
                            }
                            let (_, _, sidecar) = decode_world_spatial_entities_delta_with_sidecar(
                                delta.payload,
                                fields,
                            )
                            .map_err(|error| format!("{error:?}"))?;
                            if let Some(DeltaSidecar::PartyIcons(icons)) = sidecar {
                                let shield = icons
                                    .iter()
                                    .find(|icon| icon.entity == entity)
                                    .ok_or("peer shield")?
                                    .shield;
                                if authority.visibility_busy.get() {
                                    return Ok::<_, Box<dyn Error>>(shield);
                                }
                                assert_eq!(shield, 3, "initial member shield");
                                authority.party_shield.set(4);
                                authority.visibility_busy.set(true);
                            }
                        }
                    })
                    .await;
                    client.shutdown().await?;
                    assert_eq!(
                        observed.ok().transpose()?,
                        Some(4),
                        "leadership change must publish against the last visible incarnation"
                    );
                    Ok::<_, Box<dyn Error>>(())
                };
                let (_, result) = tokio::join!(serving, driving);
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "party shield connection test panicked")?
        .map_err(Into::into)
}

#[test]
fn leadership_shield_write_times_out_within_visibility_budget() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                tokio::time::pause();
                let (updates, _) = tokio::sync::watch::channel(());
                let authority = ShieldAuthority {
                    party_peer: None,
                    party_shield: Cell::new(4),
                    visibility_busy: Cell::new(false),
                    party_updates: Some(updates.clone()),
                };
                let ids = [6, 42, 134];
                let mut admitted = positioned()?;
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(PRODUCTION_OFFERED_CAPABILITIES, &ids)
                        .filter(|selected| selected.as_slice() == ids)
                        .ok_or("party shield capabilities")?;
                // The peer stops reading after the join. Only the next frame's
                // length prefix fits, so a retry on this stream would corrupt it.
                let (mut server, mut client) = tokio::io::duplex(4);
                let serving = async move {
                    tokio::time::timeout(
                        Duration::from_millis(500),
                        serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS),
                    )
                    .await
                };
                let join = async {
                    loop {
                        let frame =
                            crate::gameplay_transport::tcp_tls::read_frame(&mut client).await?;
                        if decode_wire_envelope(&frame)?.message_type()
                            == MessageType::SnapshotCommit
                        {
                            updates.send_replace(());
                            return Ok::<_, Box<dyn Error>>(());
                        }
                    }
                };
                let (end, joined) = tokio::join!(serving, join);
                joined?;
                assert!(
                    matches!(end, Ok(ConnectionEnd::AdmittedThenControlLost(_))),
                    "a stalled leadership shield write must end within the visibility budget: {end:?}"
                );
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "shield backpressure test panicked")?
        .map_err(Into::into)
}
