//! M04 client replay capture: push an adjacent player into a free adjacent cell and retain the
//! exact WORLD_SPATIAL_ENTITIES payload delivered to the pushing client.

use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind};
use oteryn_protocol_oteryn::creature_push::*;
use oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
use oteryn_protocol_oteryn::world_spatial_entities::{
    DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, EntityFields, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
    decode_world_spatial_entities_delta_with_fields,
};
use std::io::Write as _;

const DIRECTIONS: [StepDirection; 4] = [
    StepDirection::North,
    StepDirection::East,
    StepDirection::South,
    StepDirection::West,
];

fn distance(a: TilePos, b: TilePos) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn position(at: TilePos) -> ActorPosition {
    ActorPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err("M04.client capture timed out".into()),
    };
    if let Err(error) = &result {
        evidence(&format!("M04_CLIENT_GAP error={error}"));
    }
    if result.is_ok() {
        evidence("e2e_capture scenario=M04.client status=CAPTURED");
    } else {
        evidence(&format!(
            "e2e_all scenario=M04.client status=FAIL seconds={:.3}",
            started.elapsed().as_secs_f64()
        ));
    }
}

fn own(client: &DevClientSession) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    let entities = client.world_entities().ok_or("M04 entity view missing")?;
    entities
        .iter()
        .find(|entity| {
            entity.kind == EntityKind::Player && &entity.entity.identity == entities.own_identity()
        })
        .copied()
        .ok_or_else(|| "M04 own entity missing".into())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // Global parity: https://tibia.fandom.com/wiki/Push describes the native drag.
    let directory = required("E2E_ALL_CAPTURE_DIR")?;
    let capture = oteryn_dev_client::WireCapture::default();
    let mut pusher = connect_character_recording(clients, 0x94, 1, Some(capture.clone())).await?;
    let baseline = pusher
        .session_mut()
        .admission_snapshot(STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY)
        .filter(|snapshot| snapshot.snapshot_type == SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2)
        .ok_or("M04 admission world entity snapshot missing")?
        .revision;
    let mut target = with_peer_liveness(&mut pusher, connect_character(clients, 0x95, 0)).await?;
    let pusher_at = tile(pusher.world_spatial().actor_position)?;
    let start = tile(target.world_spatial().actor_position)?;
    let path = with_peer_liveness(
        &mut pusher,
        route_work(&mut target, move || {
            Ok(route(world, start, |at| {
                at.floor == pusher_at.floor
                    && distance(at, pusher_at) == 1
                    && DIRECTIONS.into_iter().any(|direction| {
                        destination(world, at, direction).is_some_and(|next| {
                            next.floor == at.floor
                                && next != pusher_at
                                && distance(next, pusher_at) == 1
                        })
                    })
            }))
        }),
    )
    .await?
    .ok_or("M04 no adjacent player push lane")?;
    with_peer_liveness(&mut pusher, walk_exact(&mut target, world, &path)).await?;
    let before = tile(target.world_spatial().actor_position)?;
    let reference = own(&target)?.entity;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !pusher
        .world_entities()
        .and_then(|entities| entities.get(&reference))
        .is_some_and(|entity| entity.position == position(before))
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("M04 pushing client did not observe adjacent player".into());
        }
        pusher.service_liveness(Duration::from_millis(25)).await?;
        target.service_liveness(Duration::from_millis(25)).await?;
    }
    let before_blocked = pusher.last_server_sequence();
    let stop_before_blocked = stop_walk(&mut pusher).await?;
    let blocked_intent = encode_creature_push_intent(&CreaturePushIntent {
        target: reference,
        destination: position(pusher_at),
    })
    .map_err(|error| format!("M04 blocked push encode: {error:?}"))?;
    let blocked = pusher
        .session_mut()
        .gated_command(
            CAPABILITY_CREATURE_PUSH_V1,
            COMMAND_TYPE_CREATURE_PUSH_INTENT,
            &blocked_intent,
        )
        .await?;
    evidence(&format!(
        "M04_REFUSAL command_id={} server_sequence={} payload={:?}",
        blocked.command_id, blocked.server_sequence, blocked.payload
    ));
    if blocked.status != CommandStatus::Accepted || blocked.payload != [8, 5] {
        return Err(format!("M04 occupied destination reply: {blocked:?}").into());
    }
    target.service_liveness(Duration::from_millis(25)).await?;
    if target.world_spatial().actor_position != position(before) {
        return Err("M04 occupied push moved the target session".into());
    }
    if pusher
        .world_entities()
        .and_then(|entities| entities.get(&reference))
        .is_none_or(|entity| entity.position != position(before))
    {
        return Err("M04 occupied push changed the visible player".into());
    }
    let landing = DIRECTIONS
        .into_iter()
        .filter_map(|direction| destination(world, before, direction))
        .find(|at| at.floor == before.floor && *at != pusher_at && distance(*at, pusher_at) == 1)
        .ok_or("M04 no free push landing")?;
    if landing == before {
        return Err("M04 push landing equals the target's original position".into());
    }
    let intent = encode_creature_push_intent(&CreaturePushIntent {
        target: reference,
        destination: position(landing),
    })
    .map_err(|error| format!("M04 push encode: {error:?}"))?;
    let before_stop = pusher.last_server_sequence();
    let stop_before_push = stop_walk(&mut pusher).await?;
    let before_push = pusher.last_server_sequence();
    let sent_at = tokio::time::Instant::now();
    let reply = pusher
        .session_mut()
        .gated_command(
            CAPABILITY_CREATURE_PUSH_V1,
            COMMAND_TYPE_CREATURE_PUSH_INTENT,
            &intent,
        )
        .await?;
    if reply.status != CommandStatus::Accepted || reply.payload != [8, 1] {
        return Err(format!("M04 push reply: {reply:?}").into());
    }
    let elapsed = u64::try_from(sent_at.elapsed().as_millis())?;
    oteryn_dev_client::native_session::assert_player_push_delay(elapsed)?;
    let delta_sequence = assert_first_push_publication(
        &mut pusher,
        before_push,
        baseline,
        reference,
        position(landing),
        position(pusher_at),
    )
    .await?;
    assert_no_collateral(&mut pusher)?;
    with_peer_liveness(&mut pusher, async {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while target.world_spatial().actor_position == position(before) {
            let remaining = deadline
                .checked_duration_since(tokio::time::Instant::now())
                .ok_or("M04 target did not receive the push movement")?;
            assert_collateral_events(target.wait_for_events(remaining).await?)?;
        }
        if target.world_spatial().actor_position != position(landing) {
            return Err("M04 target session received the wrong landing".into());
        }
        logout_without_collateral(&mut target, clients.url).await?;
        Ok(())
    })
    .await?;
    let previous = target.join_snapshot().game_session_id;
    drop(target);
    let relogged = with_peer_liveness(&mut pusher, connect_character(clients, 0x95, 0)).await?;
    if relogged.world_spatial().actor_position != position(landing)
        || relogged.join_snapshot().game_session_id == previous
    {
        return Err("M04 relog did not restore the pushed landing".into());
    }
    evidence(&format!(
        "M04_RELOG_PASS before={before:?} landing={landing:?}"
    ));
    assert_saved_position(clients, 0, landing).await?;
    let mut relogged = relogged;
    with_peer_liveness(&mut pusher, async {
        logout_without_collateral(&mut relogged, clients.url).await?;
        Ok(())
    })
    .await?;
    drop(relogged);
    logout_without_collateral(&mut pusher, clients.url).await?;
    let session = pusher.join_snapshot().game_session_id;
    let logout_sequence = pusher.last_server_sequence();
    drop(pusher);
    let (frames, _) = capture.finish().await?;
    use sha2::{Digest, Sha256};
    let coordinates = |position: ActorPosition| [position.x, position.y, i32::from(position.floor)];
    let digest: [u8; 32] = Sha256::digest(&frames).into();
    let metadata = serde_json::json!({
        "sha256": digest,
        "character": clients.characters[1],
        "session": session.as_bytes(),
        "target": reference.identity,
        "generation": reference.generation,
        "before": coordinates(position(before)),
        "landing": coordinates(position(landing)),
        "commands": [
            [before_blocked, stop_before_blocked.command_id, stop_before_blocked.server_sequence],
            [stop_before_blocked.server_sequence, blocked.command_id, blocked.server_sequence],
            [before_stop, stop_before_push.command_id, stop_before_push.server_sequence],
            [before_push, reply.command_id, reply.server_sequence],
        ],
        "delta": delta_sequence,
        "elapsed": elapsed,
        "logout_sequence": logout_sequence,
    });
    let metadata_bytes = serde_json::to_vec(&metadata)?;
    let hashes = [Sha256::digest(&frames), Sha256::digest(&metadata_bytes)].map(|hash| {
        hash.iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    });
    for (name, bytes) in [
        ("m04-inbound.bin", frames),
        ("m04-binding.json", metadata_bytes),
    ] {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(Path::new(&directory).join(name))?
            .write_all(&bytes)?;
    }
    evidence(&format!(
        "M04_CAPTURE_BOUND m04-inbound.bin={} m04-binding.json={}",
        hashes[0], hashes[1]
    ));
    Ok(())
}

pub(super) async fn assert_saved_position(
    clients: &SeamClients<'_>,
    index: usize,
    expected: TilePos,
) -> TestResult {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let saved: (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    let expected = (
        i32::from(expected.x),
        i32::from(expected.y),
        -i16::from(expected.floor),
    );
    if saved != expected {
        return Err(format!("M04 saved position {saved:?}, expected {expected:?}").into());
    }
    Ok(())
}

pub(super) async fn with_peer_liveness<T>(
    client: &mut DevClientSession,
    work: impl std::future::Future<Output = TestResult<T>>,
) -> TestResult<T> {
    super::mp::observations::while_servicing_liveness(work, async || {
        client.service_liveness(Duration::from_millis(25)).await?;
        assert_no_collateral(client)
    })
    .await?
}

pub(super) fn assert_no_collateral(client: &mut DevClientSession) -> TestResult {
    assert_collateral_events(client.take_events())
}

fn assert_collateral_events(events: Vec<oteryn_dev_client::SessionEvent>) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for event in events {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::AchievementEarned(_)
        ) {
            return Err(
                format!("M04 unexpected item, container or grant publication: {event:?}").into(),
            );
        }
    }
    Ok(())
}

pub(super) async fn logout_without_collateral(
    client: &mut DevClientSession,
    url: &str,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    loop {
        let combat = client
            .session_mut()
            .combat_state()
            .ok_or("M04 missing combat observation")?;
        if !combat.in_fight {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("M04 combat lock remained active before logout".into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        assert_no_collateral(client)?;
    }
    harness_support::asserted_logout(client, url).await?;
    assert_no_collateral(client)
}

async fn stop_walk(
    client: &mut DevClientSession,
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    use oteryn_protocol_oteryn::target_move::{
        CAPABILITY_TARGET_MOVE_V1, COMMAND_TYPE_TARGET_MOVE_INTENT,
    };
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_TARGET_MOVE_V1,
            COMMAND_TYPE_TARGET_MOVE_INTENT,
            &[16, 1],
        )
        .await?;
    if reply.status != CommandStatus::Accepted || reply.payload != [8, 1] {
        return Err(format!("M04 native drag stop refused: {reply:?}").into());
    }
    Ok(reply)
}

pub(super) async fn walk_exact(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("M04 route landing missing")?;
        harness_support::route_step_expected(client, direction, expected).await?;
        assert_no_collateral(client)?;
        verdict::Harness::global().progress("walk");
    }
    Ok(())
}

pub(super) async fn assert_first_push_publication(
    client: &mut DevClientSession,
    before_push: u64,
    baseline: u64,
    reference: oteryn_dev_client::EntityRef,
    landing: ActorPosition,
    pusher_position: ActorPosition,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let delta = loop {
        if let Some(delta) = client
            .session_mut()
            .raw_world_entity_deltas()
            .iter()
            .find(|delta| delta.server_sequence > before_push)
        {
            break delta.clone();
        }
        let remaining = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or("M04 push did not publish a spatial delta")?;
        assert_collateral_events(client.wait_for_events(remaining).await?)?;
    };
    if delta.delta_type != DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2 || delta.base_revision < baseline {
        return Err("M04 unexpected spatial delta type or revision".into());
    }
    let fields = EntityFields::selected(client.session_mut().selected_capabilities());
    let (decoded, _) = decode_world_spatial_entities_delta_with_fields(&delta.payload, fields)
        .map_err(|error| format!("M04 spatial payload: {error:?}"))?;
    let moved = decoded
        .update
        .iter()
        .find(|entity| entity.entity == reference)
        .ok_or("M04 spatial payload omitted pushed player")?;
    if decoded.actor_position != pusher_position
        || moved.position != landing
        || decoded.update.len() != 1
        || !decoded.enter.is_empty()
        || !decoded.leave.is_empty()
    {
        return Err("M04 pushed player delta has wrong landing".into());
    }
    assert_no_collateral(client)?;
    Ok(delta.server_sequence)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_dev_client::{AppliedDelta, CharacterInventory, SessionEvent};

    #[test]
    fn m04_checks_the_inventory_event_returned_by_an_event_wait() {
        let event = SessionEvent::Inventory(AppliedDelta {
            server_sequence: 9,
            base_revision: 0,
            new_revision: 1,
            value: CharacterInventory::default(),
        });
        assert!(assert_collateral_events(vec![event]).is_err());
    }
}
