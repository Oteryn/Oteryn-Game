//! Replays the server owner’s Rat snapshot, chase, flee and vanish payloads.
use oteryn_client::play::{PlayEvent, PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{
    self as wire, world_object, world_spatial, world_spatial_entities as spatial,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use spatial::{EntityKind, EntityRef, WorldSpatialEntity};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPABILITIES: &[u32] = &[spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES];
// Domain 1 payloads from the PostgreSQL owner test's W01A_SPATIAL_CAPTURE.
const RECORDING: &str = r#"[
    [10, 32, 0, 132, 196, 80, 122, 120, 50, 129, 47, 54, 14, 108, 147, 92, 19, 98, 204, 199, 29, 87, 183, 64, 93, 129, 157, 6, 217, 166, 86, 114, 243, 76, 18, 6, 8, 8, 16, 24, 24, 14, 26, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 34, 34, 8, 1, 18, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 24, 1, 34, 6, 8, 8, 16, 24, 24, 14, 40, 3, 56, 100, 34, 34, 8, 2, 18, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 24, 1, 34, 6, 8, 4, 16, 24, 24, 14, 40, 3, 56, 100],
    [10, 32, 0, 132, 196, 80, 122, 120, 50, 129, 47, 54, 14, 108, 147, 92, 19, 98, 204, 199, 29, 87, 183, 64, 93, 129, 157, 6, 217, 166, 86, 114, 243, 76, 18, 6, 8, 8, 16, 24, 24, 14, 34, 34, 8, 2, 18, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 24, 1, 34, 6, 8, 6, 16, 24, 24, 14, 40, 2, 56, 100],
    [10, 32, 0, 132, 196, 80, 122, 120, 50, 129, 47, 54, 14, 108, 147, 92, 19, 98, 204, 199, 29, 87, 183, 64, 93, 129, 157, 6, 217, 166, 86, 114, 243, 76, 18, 6, 8, 8, 16, 24, 24, 14, 34, 34, 8, 2, 18, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 24, 1, 34, 6, 8, 1, 16, 24, 24, 14, 40, 2, 56, 6],
    [10, 32, 0, 132, 196, 80, 122, 120, 50, 129, 47, 54, 14, 108, 147, 92, 19, 98, 204, 199, 29, 87, 183, 64, 93, 129, 157, 6, 217, 166, 86, 114, 243, 76, 18, 6, 8, 8, 16, 24, 24, 14, 42, 20, 10, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 16, 1]
]"#;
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
    let [snapshot, chase, flee, vanish]: [Vec<u8>; 4] = serde_json::from_str(RECORDING)?;
    let join = spatial::decode_world_spatial_entities_snapshot(&snapshot)
        .map_err(|error| format!("recorded snapshot: {error:?}"))?;
    let rat = *join
        .entities
        .iter()
        .find(|row| row.kind == EntityKind::Creature)
        .ok_or("recorded Rat")?;
    let moved = |payload: &[u8]| -> TestResult<WorldSpatialEntity> {
        let delta = spatial::decode_world_spatial_entities_delta(payload)
            .map_err(|error| format!("recorded delta: {error:?}"))?;
        delta
            .update
            .into_iter()
            .find(|row| row.entity == rat.entity)
            .ok_or_else(|| "recorded movement".into())
    };
    let chasing = moved(&chase)?;
    let fleeing = moved(&flee)?;
    let tile = |position: world_spatial::ActorPosition| TileCoord::new(position.x, position.y);
    let own = join.actor_position;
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
        admit(&mut peer, &snapshot),
    )?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    let mut view = PlayView::new(tile(own), own.floor, &[])?;
    let initial = tile(rat.position);
    let near = tile(chasing.position);
    let away = tile(fleeing.position);
    assert_ne!(initial, near);
    assert_ne!(near, away);
    observe_rat(&mut view, &link, rat.entity, Some(rat)).await?;
    select_rat(&mut view, rat.entity, initial)?;

    send(&mut peer, 2, &chase).await?;
    observe_rat(&mut view, &link, rat.entity, Some(chasing)).await?;
    assert!(!drawn_at(&view, initial));
    select_rat(&mut view, rat.entity, near)?;

    send(&mut peer, 3, &flee).await?;
    observe_rat(&mut view, &link, rat.entity, Some(fleeing)).await?;
    assert!(!drawn_at(&view, near));
    select_rat(&mut view, rat.entity, away)?;

    send(&mut peer, 4, &vanish).await?;
    observe_rat(&mut view, &link, rat.entity, None).await?;
    assert_eq!(view.scene().target(), None);
    assert!(!drawn_at(&view, away));

    drop(link);
    tokio::time::timeout(DEADLINE, task).await??;
    Ok(())
}

fn select_rat(view: &mut PlayView, rat: EntityRef, tile: TileCoord) -> TestResult {
    assert!(drawn_at(view, tile));
    view.click(tile)?;
    let selected = view.scene().target().ok_or("visible rat is selectable")?;
    assert_eq!((selected.entity, selected.tile), (Some(rat), tile));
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
    rat: EntityRef,
    expected: Option<WorldSpatialEntity>,
) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        loop {
            match link.poll() {
                Some(PlayEvent::Pushed(pushed)) => {
                    view.apply_pushed(&pushed)?;
                    if let Some(entities) = pushed.entities {
                        let observed = entities.into_iter().find(|entity| entity.entity == rat);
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

async fn admit(peer: &mut DuplexStream, snapshot: &[u8]) -> TestResult {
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
                payload: snapshot,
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

async fn send(peer: &mut DuplexStream, sequence: u64, payload: &[u8]) -> TestResult {
    write_frame(
        peer,
        &wire::encode_state_delta(
            1,
            sequence,
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            sequence - 1,
            sequence,
            spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            payload,
        )?,
    )
    .await?;
    Ok(())
}
