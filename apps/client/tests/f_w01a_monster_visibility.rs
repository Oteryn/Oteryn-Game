//! Replays the spatial deltas of a rat entering, chasing, fleeing and leaving.
use oteryn_client::play::{PlayEvent, PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{
    self as wire, world_object, world_spatial, world_spatial_entities as spatial,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use spatial::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesDelta, WorldSpatialEntity};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPABILITIES: &[u32] = &[spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES];
const CONTENT: [u8; 32] = [7; 32];
const OWN: world_spatial::ActorPosition = world_spatial::ActorPosition {
    x: 100,
    y: 200,
    floor: 0,
};
const RAT: EntityRef = EntityRef {
    identity: id(6),
    generation: 1,
};
const DEADLINE: Duration = Duration::from_secs(5);

const fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

#[test]
fn f_w01a_rat_frames_move_the_visible_target_then_remove_it_on_vanish() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
}

async fn replay() -> TestResult {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, ()) = tokio::try_join!(
        async {
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(
                Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: wire::CharacterId::decode(&id(4))?,
                        admission_material: b"w01a-visibility",
                        client_build_id: "w01a-visibility",
                        supported_capabilities: CAPABILITIES,
                        deadline: DEADLINE,
                    },
                )
                .await?,
            )
        },
        admit(&mut peer),
    )?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    let mut view = PlayView::new(TileCoord::new(OWN.x, OWN.y), OWN.floor, &[])?;
    let initial = TileCoord::new(103, 200);
    let near = TileCoord::new(102, 200);
    send(&mut peer, 2, vec![rat(initial.x, false)], vec![], vec![]).await?;
    observe_rat(&mut view, &link, Some(rat(initial.x, false))).await?;
    select_rat(&mut view, initial)?;

    send(&mut peer, 3, vec![], vec![rat(near.x, false)], vec![]).await?;
    observe_rat(&mut view, &link, Some(rat(near.x, false))).await?;
    assert!(!drawn_at(&view, initial));
    select_rat(&mut view, near)?;

    send(&mut peer, 4, vec![], vec![rat(initial.x, true)], vec![]).await?;
    observe_rat(&mut view, &link, Some(rat(initial.x, true))).await?;
    assert!(!drawn_at(&view, near));
    select_rat(&mut view, initial)?;

    send(&mut peer, 5, vec![], vec![], vec![RAT]).await?;
    observe_rat(&mut view, &link, None).await?;
    assert_eq!(view.scene().target(), None);
    assert!(!drawn_at(&view, initial));

    drop(link);
    tokio::time::timeout(DEADLINE, task).await??;
    Ok(())
}

fn select_rat(view: &mut PlayView, tile: TileCoord) -> TestResult {
    assert!(drawn_at(view, tile));
    view.click(tile)?;
    let selected = view.scene().target().ok_or("visible rat is selectable")?;
    assert_eq!((selected.entity, selected.tile), (Some(RAT), tile));
    Ok(())
}

fn drawn_at(view: &PlayView, tile: TileCoord) -> bool {
    let scene = view.scene();
    scene
        .sprites()
        .instances()
        .iter()
        .any(|sprite| sprite.position == scene.view().tile_to_screen(tile))
}

async fn observe_rat(
    view: &mut PlayView,
    link: &PlayLink,
    expected: Option<WorldSpatialEntity>,
) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        loop {
            match link.poll() {
                Some(PlayEvent::Pushed(pushed)) => {
                    view.apply_pushed(&pushed)?;
                    if let Some(entities) = pushed.entities {
                        let observed = entities.into_iter().find(|entity| entity.entity == RAT);
                        if observed.is_some() || expected.is_none() {
                            assert_eq!(observed, expected);
                            return Ok::<(), Box<dyn std::error::Error + Send + Sync>>(());
                        }
                    }
                }
                Some(PlayEvent::Ended(class)) => {
                    return Err(format!("play ended: {class:?}").into());
                }
                _ => tokio::task::yield_now().await,
            }
        }
    })
    .await?
}

fn rat(x: i32, fleeing: bool) -> WorldSpatialEntity {
    WorldSpatialEntity {
        entity: RAT,
        kind: EntityKind::Creature,
        position: world_spatial::ActorPosition { x, ..OWN },
        detail: EntityDetail::Actor {
            direction: if fleeing {
                world_spatial::StepDirection::East
            } else {
                world_spatial::StepDirection::West
            },
            appearance_ref: 1,
            health_percent: if fleeing { 25 } else { 100 },
        },
        motion: None,
        display_name: None,
    }
}

async fn admit(peer: &mut DuplexStream) -> TestResult {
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
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;
    let own = WorldSpatialEntity {
        entity: EntityRef {
            identity: id(5),
            generation: 1,
        },
        kind: EntityKind::Player,
        ..rat(OWN.x, false)
    };
    let snapshot =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: CONTENT,
            actor_position: OWN,
            own_identity: own.entity.identity,
            entities: vec![own],
        })
        .map_err(|error| format!("spatial snapshot: {error:?}"))?;
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("overlay snapshot: {error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &snapshot,
            },
            wire::DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn send(
    peer: &mut DuplexStream,
    sequence: u64,
    enter: Vec<WorldSpatialEntity>,
    update: Vec<WorldSpatialEntity>,
    leave: Vec<EntityRef>,
) -> TestResult {
    let payload = spatial::encode_world_spatial_entities_delta(&WorldSpatialEntitiesDelta {
        content_generation: CONTENT,
        actor_position: OWN,
        enter,
        update,
        leave,
    })
    .map_err(|error| format!("spatial delta: {error:?}"))?;
    write_frame(
        peer,
        &wire::encode_state_delta(
            1,
            sequence,
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            sequence - 1,
            sequence,
            spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )?,
    )
    .await?;
    Ok(())
}
