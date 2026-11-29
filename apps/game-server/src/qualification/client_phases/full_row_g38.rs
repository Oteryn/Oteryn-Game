//! G38: Windows touch joystick and action hotbar (#3074, O035 and O056).
//! Require live client library touch assertions and served World STEP and USE receipts.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::world_map::{MapOrigin, MapTile};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};

const REPLAY: &str = "play::tests::touch_controls::e2e_g38::production_touch_door_replay";

fn verify_client_touch(capture: &std::path::Path, session_id: &str, digest: &str) -> TestResult {
    let executable = required("NODE_BOOT_G38_CLIENT_TEST")?;
    let output = std::process::Command::new("timeout")
        .args([
            "240",
            &executable,
            REPLAY,
            "--exact",
            "--ignored",
            "--test-threads=1",
        ])
        .env(
            "OTERYN_ASSET_DIR",
            concat!(env!("CARGO_MANIFEST_DIR"), "/../.."),
        )
        .env("OTERYN_G38_CAPTURE", capture)
        .env("OTERYN_G38_SESSION_ID", session_id)
        .env("OTERYN_G38_CAPTURE_SHA256", digest)
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../client"))
        .output()?;
    let mut log = output.stdout;
    log.extend_from_slice(&output.stderr);
    let log_path = capture.with_file_name("g38-replay.log");
    use std::io::Write;
    std::fs::File::create_new(&log_path)?.write_all(&log)?;
    let rendered = String::from_utf8(log)?;
    let passed = format!("test {REPLAY} ... ok");
    if !output.status.success()
        || rendered.lines().filter(|line| *line == passed).count() != 1
        || !rendered
            .lines()
            .any(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
    {
        return Err(format!("step=client-replay;log={}\n{rendered}", log_path.display()).into());
    }
    evidence(&format!(
        "e2e_all scenario=G38.client status=PASS seconds=0 evidence=replay:{}",
        log_path.display()
    ));
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    // The approach, return and joystick replay each wait for the server's pacing.
    let result =
        verdict::indexed_timeout(Duration::from_secs(600), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "production-touch-replay-and-live-door-state".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G38.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn fixed_landing(at: TilePos, direction: StepDirection) -> TilePos {
    use StepDirection::*;
    let (dx, dy) = match direction {
        North => (0, -1),
        NorthEast => (1, -1),
        East => (1, 0),
        SouthEast => (1, 1),
        South => (0, 1),
        SouthWest => (-1, 1),
        West => (-1, 0),
        NorthWest => (-1, -1),
    };
    TilePos {
        x: at.x.checked_add_signed(dx).expect("fixed G38 x"),
        y: at.y.checked_add_signed(dy).expect("fixed G38 y"),
        ..at
    }
}

async fn step_receipt(
    client: &mut DevClientSession,
    direction: StepDirection,
    expected: TilePos,
) -> TestResult {
    let before = client.world_spatial().actor_position;
    let outcome = client.step(direction).await?;
    evidence(&format!(
        "G38_STEP command_id={} server_sequence={} direction={direction:?} target={expected:?} status={:?} disposition={:?} wait_ms={}",
        outcome.command_id,
        outcome.result_server_sequence,
        outcome.status,
        outcome.disposition,
        outcome.step_wait_ms
    ));
    if outcome.disposition == StepDisposition::Blocked {
        let occupants = client.world_entities().into_iter().flat_map(|entities| {
            entities.iter().filter_map(|entity| {
                (entity.entity.identity != *entities.own_identity()
                    && tile(entity.position).ok() == Some(expected)
                    && matches!(
                        entity.kind,
                        oteryn_dev_client::EntityKind::Creature
                            | oteryn_dev_client::EntityKind::Npc
                            | oteryn_dev_client::EntityKind::Player
                    ))
                .then_some(entity.entity)
            })
        });
        let occupant = harness_support::route_occupant(
            client.world_spatial().actor_position == before,
            occupants,
        )?;
        return Err(format!("fixed G38 route blocked by {occupant:?} at {expected:?}").into());
    }
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != StepDisposition::Moved
        || outcome.step_wait_ms == 0
        || outcome.world_spatial_delta.as_ref().is_none_or(|delta| {
            delta.server_sequence <= outcome.result_server_sequence
                || tile(delta.value.actor_position).ok() != Some(expected)
        })
        || tile(client.world_spatial().actor_position)? != expected
    {
        return Err(format!("step={direction:?};needed={expected:?};observed={outcome:?}").into());
    }
    verdict::Harness::global().progress("G38 step receipt");
    tokio::time::sleep(Duration::from_millis(u64::from(outcome.step_wait_ms))).await;
    Ok(())
}

async fn hotbar_use(
    client: &mut DevClientSession,
    placement: &[u8],
    position: ActorPosition,
    ordinal: u8,
    revision: u64,
    appearance: u16,
) -> TestResult<u64> {
    let before = client.last_server_sequence();
    let outcome = client.use_object(placement, revision).await?;
    evidence(&format!(
        "G38_USE command_id={} server_sequence={} position={position:?} ordinal={ordinal} revision={revision} status={:?} disposition={:?}",
        outcome.command_id, outcome.result_server_sequence, outcome.status, outcome.disposition
    ));
    if outcome.status != CommandStatus::Accepted || outcome.disposition != UseDisposition::Committed
    {
        return Err(format!("step=hotbar-use;observed={outcome:?}").into());
    }
    let next_revision = revision.checked_add(1).ok_or("door revision overflow")?;
    let expected = MapOrigin::BaseOrdinal {
        ordinal,
        object_revision: next_revision,
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut published = false;
        for event in client.take_events() {
            match event {
                SessionEvent::WorldMap(delta)
                    if delta.server_sequence > before
                        && delta.server_sequence <= outcome.result_server_sequence
                        && (delta
                            .value
                            .tiles
                            .iter()
                            .any(|cell| cell.position == position)
                            || delta.value.cleared.contains(&position)) =>
                {
                    return Err(format!(
                        "step=hotbar-map;observed=unexpected-pre-receipt-door-update;sequence={}",
                        delta.server_sequence
                    )
                    .into());
                }
                SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::InventoryCapacity(_) => {
                    return Err(
                        format!("step=hotbar-use;observed=collateral-state:{event:?}").into(),
                    );
                }
                SessionEvent::WorldMap(delta)
                    if delta.server_sequence > outcome.result_server_sequence =>
                {
                    if let Some(cell) =
                        published_door_tile(&delta.value, placement, position, published)?
                    {
                        let mut doors = cell.items.iter().filter(|item| {
                            matches!(item.origin, MapOrigin::BaseOrdinal { ordinal: seen, .. } if seen == ordinal)
                        });
                        let door = doors
                            .next()
                            .ok_or("step=hotbar-map;observed=door-missing")?;
                        if door.origin != expected
                            || door.appearance_id != appearance
                            || doors.next().is_some()
                        {
                            return Err(format!(
                                "step=hotbar-map;observed={door:?};needed={expected:?}/appearance-{appearance}"
                            ).into());
                        }
                        if published {
                            return Err("step=hotbar-map;observed=duplicate-door-update".into());
                        }
                        published = true;
                    }
                }
                SessionEvent::WorldMapSnapshot(frame)
                    if frame.server_sequence > outcome.result_server_sequence =>
                {
                    return Err("step=hotbar-map;observed=snapshot-before-door-delta".into());
                }
                _ => {}
            }
        }
        if published {
            return Ok(next_revision);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=hotbar-map;observed=missing-door-update".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn published_door_tile<'a>(
    delta: &'a oteryn_protocol_oteryn::world_map::WorldMapViewDelta,
    placement: &[u8],
    position: ActorPosition,
    already_published: bool,
) -> TestResult<Option<&'a MapTile>> {
    if !placement.starts_with(&delta.header.bundle_digest) {
        return Err("step=hotbar-map;observed=wrong-bundle-digest".into());
    }
    if delta.cleared.contains(&position) {
        return Err("step=hotbar-map;observed=door-tile-cleared".into());
    }
    let tile = delta.tiles.iter().find(|tile| tile.position == position);
    if tile.is_none() && !already_published {
        return Err("step=hotbar-map;observed=first-map-delta-lacks-door".into());
    }
    Ok(tile)
}

fn observe_door_frame(
    event: SessionEvent,
    after: u64,
    position: ActorPosition,
    observed: &mut Option<([u8; 32], MapTile)>,
) {
    match event {
        SessionEvent::WorldMapSnapshot(frame) if frame.server_sequence > after => {
            *observed = frame
                .value
                .tiles
                .into_iter()
                .find(|tile| tile.position == position)
                .map(|tile| (frame.value.header.bundle_digest, tile));
        }
        SessionEvent::WorldMap(frame) if frame.server_sequence > after => {
            if let Some(tile) = frame
                .value
                .tiles
                .into_iter()
                .find(|tile| tile.position == position)
            {
                *observed = Some((frame.value.header.bundle_digest, tile));
            } else if frame.value.cleared.contains(&position) {
                *observed = None;
            }
        }
        _ => {}
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    use StepDirection::*;

    let world = load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let capture = std::sync::Arc::new(std::sync::Mutex::new(
        oteryn_dev_client::wire_capture::WireCapture::default(),
    ));
    let mut client = connect_character_captured(clients, 0xe9, 1, Some(capture.clone())).await?;
    for capability in [
        CAPABILITY_PACED_MOVEMENT_V1,
        CAPABILITY_DIAGONAL_MOVEMENT_V1,
    ] {
        if !client.selected_capabilities().contains(&capability) {
            return Err(format!("step=admit;needed=capability-{capability}").into());
        }
    }
    // Fixed Newhaven start, approach and return. A map or collision change must
    // fail the prescribed journey instead of finding another door or detour.
    let start = TilePos {
        x: 32369,
        y: 32238,
        floor: -7,
    };
    if tile(client.world_spatial().actor_position)? != start {
        return Err("step=admit;observed=unexpected-start-tile".into());
    }
    let mut at = start;
    let approach_sequence = client.last_server_sequence();
    for (direction, count) in [
        (North, 1),
        (South, 1),
        (NorthEast, 1),
        (SouthWest, 1),
        (North, 22),
        (East, 17),
        (South, 7),
        (East, 7),
        (South, 3),
        (East, 1),
        (South, 9),
        (East, 7),
    ] {
        for _ in 0..count {
            at = fixed_landing(at, direction);
            step_receipt(&mut client, direction, at).await?;
        }
    }
    let door = TilePos {
        x: 32402,
        y: 32235,
        floor: -7,
    };
    let ordinal = 2;
    let key = crate::map::view::placement_key(door, ordinal).ok_or("invalid G38 placement")?;
    let closed = world
        .base()
        .tile(door.x, door.y, door.floor)
        .and_then(|cell| cell.appearance(ordinal))
        .ok_or("missing authored G38 door")?;
    let open = crate::map::door::open_of(u32::from(closed))
        .and_then(|id| u16::try_from(id).ok())
        .ok_or("missing open G38 door appearance")?;
    let position = ActorPosition {
        x: door.x.into(),
        y: door.y.into(),
        floor: -i16::from(door.floor),
    };
    let mut observed = None;
    client.service_liveness(Duration::from_millis(50)).await?;
    for event in client.take_events() {
        observe_door_frame(event, approach_sequence, position, &mut observed);
    }
    let (bundle_digest, observed) =
        observed.ok_or("step=hotbar-route;needed=fresh-served-door-tile")?;
    let mut doors = observed.items.iter().filter(|item| {
        matches!(item.origin, MapOrigin::BaseOrdinal { ordinal: seen, .. } if seen == ordinal)
    });
    let closed_origin = MapOrigin::BaseOrdinal {
        ordinal,
        object_revision: 0,
    };
    let initial_door = doors
        .next()
        .ok_or("step=hotbar-route;needed=served-closed-door")?;
    if initial_door.origin != closed_origin
        || initial_door.appearance_id != closed
        || doors.next().is_some()
    {
        return Err(format!("step=hotbar-route;observed={initial_door:?};needed={closed_origin:?}/appearance-{closed}").into());
    }
    let mut placement = bundle_digest.to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let wire_len = || -> TestResult<usize> {
        Ok(capture
            .lock()
            .map_err(|_| "G38 capture lock poisoned")?
            .server
            .len())
    };
    let approach_end = wire_len()?;
    let open_revision = hotbar_use(&mut client, &placement, position, ordinal, 0, open).await?;
    let open_end = wire_len()?;
    hotbar_use(
        &mut client,
        &placement,
        position,
        ordinal,
        open_revision,
        closed,
    )
    .await?;

    let transcript = {
        let mut capture = capture.lock().map_err(|_| "G38 capture lock poisoned")?;
        std::mem::take(&mut *capture)
    };
    let capture_root = required("NODE_BOOT_G38_CAPTURE_DIR")?;
    let capture_path = std::path::Path::new(&capture_root).join("g38-wire.json");
    use sha2::Digest;
    use std::io::Write;
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let session_id = hex(client.join_snapshot().game_session_id.as_bytes());
    let capture_bytes = serde_json::to_vec(&serde_json::json!({
        "schema": "OTERYN_G38_WIRE_V1",
        "approach_end": approach_end,
        "open_end": open_end,
        "character_id": hex(&clients.characters[1]),
        "game_session_id": session_id,
        "server_wire": hex(&transcript.server),
        "commands": hex(&transcript.commands),
        "closed_appearance": closed,
        "open_appearance": open,
    }))?;
    let digest = hex(&sha2::Sha256::digest(&capture_bytes));
    std::fs::File::create_new(&capture_path)?.write_all(&capture_bytes)?;
    evidence(&format!(
        "G38_CAPTURE path={} sha256={digest}",
        capture_path.display()
    ));
    evidence("G38_CHECK step=hotbar-use open-and-close=PASS");
    for (direction, count) in [
        (West, 7),
        (North, 9),
        (West, 1),
        (North, 3),
        (West, 7),
        (North, 7),
        (West, 12),
        (South, 13),
        (West, 3),
        (South, 9),
        (West, 2),
    ] {
        for _ in 0..count {
            at = fixed_landing(at, direction);
            step_receipt(&mut client, direction, at).await?;
        }
    }
    if tile(client.world_spatial().actor_position)? != start {
        return Err("step=restore-position;observed=not-at-start".into());
    }
    let logged_out_session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    let mut relog = connect_world(clients, 0xea).await?;
    if relog.join_snapshot().game_session_id == logged_out_session
        || tile(relog.world_spatial().actor_position)? != start
    {
        return Err("step=relog;observed=position-did-not-persist".into());
    }
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let stored: (i32, i32, i16) = sqlx::query_as(
        "SELECT p.tile_x, p.tile_y, p.tile_floor FROM game_character_last_positions p
         JOIN game_durability_reconnect_sessions s USING (character_id, world_id, character_lease_generation)
         WHERE s.game_session_id = encode($1, 'hex')::uuid AND p.character_id = encode($2, 'hex')::uuid",
    )
    .bind(logged_out_session.as_bytes().as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut database)
    .await?;
    let expected = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    if stored != expected {
        return Err(format!("step=relog;stored={stored:?};expected={expected:?}").into());
    }
    harness_support::asserted_logout(&mut relog, clients.url).await?;
    verify_client_touch(&capture_path, &session_id, &digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn door_prestate_requires_a_fresh_frame_and_discards_a_cleared_tile() {
        use oteryn_dev_client::AppliedDelta;
        use oteryn_protocol_oteryn::world_map::{MapViewHeader, WorldMapViewDelta};

        let position = ActorPosition {
            x: 10,
            y: 20,
            floor: -7,
        };
        let tile = MapTile {
            position,
            items: Vec::new(),
            more: false,
            ground_speed: 100,
        };
        let frame = |server_sequence, tiles, cleared| {
            SessionEvent::WorldMap(AppliedDelta {
                server_sequence,
                base_revision: 1,
                new_revision: 2,
                value: WorldMapViewDelta {
                    header: MapViewHeader {
                        content_generation: [0; 32],
                        bundle_digest: [1; 32],
                        reset_epoch: 0,
                        origin: position,
                        first_visible_floor: -7,
                    },
                    tiles,
                    cleared,
                },
            })
        };
        let mut seen = None;
        observe_door_frame(
            frame(40, vec![tile.clone()], Vec::new()),
            40,
            position,
            &mut seen,
        );
        assert_eq!(seen, None);
        observe_door_frame(
            frame(41, vec![tile.clone()], Vec::new()),
            40,
            position,
            &mut seen,
        );
        assert_eq!(seen, Some(([1; 32], tile)));
        observe_door_frame(
            frame(42, Vec::new(), vec![position]),
            40,
            position,
            &mut seen,
        );
        assert_eq!(seen, None);
    }

    #[test]
    fn first_post_use_map_delta_must_publish_the_door() {
        use oteryn_protocol_oteryn::world_map::{MapViewHeader, WorldMapViewDelta};

        let position = ActorPosition {
            x: 10,
            y: 20,
            floor: 7,
        };
        let mut delta = WorldMapViewDelta {
            header: MapViewHeader {
                content_generation: [0; 32],
                bundle_digest: [1; 32],
                reset_epoch: 0,
                origin: position,
                first_visible_floor: 7,
            },
            tiles: vec![MapTile {
                position: ActorPosition { x: 11, ..position },
                items: Vec::new(),
                more: false,
                ground_speed: 100,
            }],
            cleared: Vec::new(),
        };
        assert!(published_door_tile(&delta, &[1; 32], position, false).is_err());
        assert!(matches!(
            published_door_tile(&delta, &[1; 32], position, true),
            Ok(None)
        ));
        delta.tiles[0].position = position;
        assert!(matches!(
            published_door_tile(&delta, &[1; 32], position, false),
            Ok(Some(_))
        ));
    }

    #[test]
    fn source_token_has_no_spaces() {
        assert_eq!(
            token(
                "a
b"
            ),
            "a-b"
        );
    }
}
