use oteryn_client::play::{PlayEvent, PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{self as wire, world_spatial_entities as spatial};
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, EntityRef, Session, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES];
const OWN: wire::world_spatial::ActorPosition = wire::world_spatial::ActorPosition {
    x: 100,
    y: 200,
    floor: 7,
};

const BYSTANDER: EntityRef = EntityRef {
    identity: [9; 16],
    generation: 1,
};

// Domain 1, delta type 2, with the observer at (100, 200, 7).
// The same slot is first visible at generation 1, leaves, then enters at generation 2.
const HEADER: &[u8] = b"\x0a\x20\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x12\x08\x08\xc8\x01\x10\x90\x03\x18\x0e";
const ENTER: &[u8] = b"\x1a\x24\x08\x02\x12\x10\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x18\x01\x22\x08\x08\xca\x01\x10\x90\x03\x18\x0e\x28\x03\x38\x64";
const LEAVE: &[u8] =
    b"\x2a\x14\x0a\x10\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x10\x01";

async fn admit() -> Result<(Session<DuplexStream>, DuplexStream), Error> {
    let identity = [3; 16];
    let mut session_id = identity;
    session_id[6] = 0x70;
    session_id[8] = 0x80;
    let actor = spatial::WorldSpatialEntity {
        entity: EntityRef {
            identity,
            generation: 1,
        },
        kind: spatial::EntityKind::Player,
        position: OWN,
        detail: spatial::EntityDetail::Actor {
            direction: wire::world_spatial::StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
        motion: None,
        display_name: None,
    };
    let snapshot =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: OWN,
            own_identity: identity,
            entities: vec![
                actor,
                spatial::WorldSpatialEntity {
                    entity: BYSTANDER,
                    kind: spatial::EntityKind::Creature,
                    position: wire::world_spatial::ActorPosition { x: 102, ..OWN },
                    ..actor
                },
            ],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let server = async {
        oteryn_session::read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&session_id)?,
                world_id: wire::WorldId::decode(&session_id)?,
                channel_id: wire::ChannelId::decode(&session_id)?,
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
            1,
            &[
                wire::DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: 2,
                    payload: &snapshot,
                },
                wire::DomainSnapshot {
                    domain_id: 2,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &overlay,
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<_, Error>(())
    };
    let character_id = wire::CharacterId::decode(&session_id)?;
    let (served, session) = tokio::time::timeout(DEADLINE, async {
        tokio::join!(
            server,
            Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id,
                    admission_material: b"creature-leave-replay",
                    client_build_id: "creature-leave-fixture",
                    supported_capabilities: CAPS,
                    deadline: DEADLINE,
                }
            )
        )
    })
    .await?;
    served?;
    Ok((session?, peer))
}

async fn replay(
    view: &mut PlayView,
    link: &PlayLink,
    peer: &mut DuplexStream,
    revision: u64,
    payload: &[u8],
    expected: &[EntityRef],
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_state_delta(1, revision + 1, 1, revision, revision + 1, 2, payload)?,
    )
    .await?;
    let mut projection = None;
    tokio::time::timeout(DEADLINE, async {
        let mut observations = tokio::time::interval(Duration::from_millis(1));
        loop {
            match link.poll() {
                Some(PlayEvent::Pushed(pushed)) => {
                    if let Some(entities) = &pushed.entities {
                        projection = Some(
                            entities
                                .iter()
                                .map(|entity| entity.entity)
                                .collect::<Vec<_>>(),
                        );
                    }
                    view.apply_pushed(&pushed)?;
                    if pushed.own == Some(OWN) {
                        return Ok::<_, Error>(());
                    }
                }
                Some(PlayEvent::Ended(class)) => {
                    return Err(format!("session ended during creature replay: {class:?}").into());
                }
                _ => {}
            }
            observations.tick().await;
        }
    })
    .await??;
    assert_eq!(
        projection.as_deref(),
        Some(expected),
        "published entities at revision {}",
        revision + 1
    );
    Ok(())
}

#[test]
fn f_w01b_creature_leave_clears_selection_and_successor_is_selectable() -> Result<(), Error> {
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
        .map_err(|_| "creature leave fixture panicked")?
}

async fn exercise() -> Result<(), Error> {
    let (session, mut peer) = admit().await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    let den = TileCoord::new(101, 200);
    let previous = EntityRef {
        identity: [8; 16],
        generation: 1,
    };
    let successor = EntityRef {
        generation: 2,
        ..previous
    };

    let first = [HEADER, ENTER].concat();
    let entry = spatial::decode_world_spatial_entities_delta(&first)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(entry.enter.len(), 1);
    assert_eq!(entry.enter[0].entity, previous);
    replay(
        &mut view,
        &link,
        &mut peer,
        1,
        &first,
        &[previous, BYSTANDER],
    )
    .await?;
    view.click(den)?;
    assert_eq!(
        view.scene().target().and_then(|target| target.entity),
        Some(previous)
    );

    let leave = [HEADER, LEAVE].concat();
    let death = spatial::decode_world_spatial_entities_delta(&leave)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(death.leave, [previous]);
    assert!(death.enter.is_empty());
    replay(&mut view, &link, &mut peer, 2, &leave, &[BYSTANDER]).await?;
    assert!(view.scene().target().is_none());
    assert_eq!(view.attack_context(den, &link), None);

    let mut entry = ENTER.to_vec();
    entry[23] = 2;
    let reentry = [HEADER, &entry].concat();
    let spawn = spatial::decode_world_spatial_entities_delta(&reentry)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(spawn.enter.len(), 1);
    assert_eq!(spawn.enter[0].entity, successor);
    replay(
        &mut view,
        &link,
        &mut peer,
        3,
        &reentry,
        &[successor, BYSTANDER],
    )
    .await?;
    assert!(view.scene().target().is_none());
    assert_eq!(view.attack_context(den, &link), Some(false));
    view.click(den)?;
    assert_eq!(
        view.scene().target().and_then(|target| target.entity),
        Some(successor)
    );
    drop(peer);
    tokio::time::timeout(DEADLINE, task).await??;
    Ok(())
}
