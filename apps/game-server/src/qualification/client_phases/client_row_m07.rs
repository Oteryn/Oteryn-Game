//! Verifies the live M07 ascent, durable relog, and original-frame client replay.
use super::*;
use oteryn_dev_client::{EntityKind, EntityRef, SessionEvent, WorldSpatialEntitiesDelta};
use oteryn_protocol_oteryn::world_object::*;
use std::collections::BTreeSet;

// Authored fixture exercised by the independent live runs. Changing its landing
// cannot make the test select another spot.
const ROPE_SPOT: TilePos = TilePos {
    x: 32496,
    y: 32083,
    floor: -9,
};

fn capture_directory(parent: &std::path::Path) -> TestResult<std::path::PathBuf> {
    let output = std::process::Command::new("mktemp")
        .arg("-d")
        .arg("--")
        .arg(parent.join("m07.XXXXXXXX"))
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "M07 capture directory: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let path = String::from_utf8(output.stdout)?;
    Ok(path.trim_end_matches('\n').into())
}

fn unsafe_actor_distance(
    kind: EntityKind,
    distance: u16,
    clear_approach: bool,
    in_fight: bool,
) -> bool {
    (distance == 0
        && matches!(
            kind,
            EntityKind::Creature | EntityKind::Npc | EntityKind::Player
        ))
        || (kind == EntityKind::Creature && (clear_approach || in_fight) && distance <= 4)
}

fn inventory_signature(
    inventory: &oteryn_dev_client::CharacterInventory,
) -> impl PartialEq + use<> {
    fn entry(item: &oteryn_dev_client::ItemEntry) -> (u32, u16, u32, u32) {
        (
            item.item_definition_ref.get(),
            item.appearance_id,
            item.count.get(),
            item.sub_type,
        )
    }
    (
        inventory.main_backpack.as_ref().map(entry),
        inventory.entries.iter().map(entry).collect::<Vec<_>>(),
        inventory
            .equipment
            .iter()
            .map(|item| (item.slot, entry(&item.item)))
            .collect::<Vec<_>>(),
    )
}

async fn committed_inventory(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE carried(id, placement) AS (
           SELECT item_instance_id, to_jsonb(bag) FROM game_item_container_slots bag
            WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, to_jsonb(gear) FROM game_character_equipment_slots gear
            WHERE character_id=encode($1,'hex')::uuid
         ), tree(id, placement, path) AS (
           SELECT id, placement, ARRAY[id] FROM carried
           UNION ALL
           SELECT child.id, child.placement, tree.path || child.id
            FROM tree JOIN (
              SELECT item_instance_id AS id, parent_item_instance_id AS parent,
                     to_jsonb(bag_item) AS placement FROM game_item_container_entries bag_item
              UNION ALL
              SELECT item_instance_id, parent_item_instance_id, to_jsonb(nested)
               FROM game_item_nested_entries nested
            ) child ON child.parent=tree.id
            WHERE NOT child.id=ANY(tree.path)
         )
         SELECT COALESCE(jsonb_agg(jsonb_build_array(tree.placement,to_jsonb(item)) ORDER BY tree.id), '[]')
          FROM tree JOIN game_item_instances item ON item.item_instance_id=tree.id",
    )
    .bind(character.as_slice())
    .fetch_one(database)
    .await?)
}

fn expected_capacity(
    inventory: &serde_json::Value,
) -> TestResult<(
    oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
    u64,
)> {
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    // Tibia Fandom item infobox weights, in centi-oz. The dedicated account
    // starts with 600 oz at level 1 in the Newhaven qualification world.
    let items = inventory
        .as_array()
        .ok_or("M07 committed inventory must be an array")?;
    let mut carried = 0;
    for row in items {
        let item = &row[1];
        let key = item["definition_production_key"]
            .as_str()
            .ok_or("M07 item key missing")?;
        let weight = match key.strip_prefix("oteryn:item.tibia.i") {
            Some("2854" | "3003" | "3559") => 1800,
            Some("3457" | "3276") => 3500,
            Some("3355") => 2200,
            Some("3561") => 2400,
            Some("3552") => 900,
            Some("34017") => 500,
            Some("3272") => 1500,
            Some("3412") => 4000,
            Some("268" | "266") => 270,
            Some("3031") => 1,
            Some("3578") => 520,
            _ => return Err(format!("M07 Global weight unavailable for {key}").into()),
        };
        let count = item["quantity"]
            .as_u64()
            .ok_or("M07 item quantity missing")?;
        carried += weight * count;
    }
    Ok((
        InventoryCapacity::from_carried(60_000, carried).ok_or("M07 invalid capacity")?,
        carried,
    ))
}

async fn require_safe_position(
    client: &mut oteryn_dev_client::DevClientSession,
    clear_approach: bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let in_fight = client
            .session_mut()
            .combat_state()
            .ok_or("M07 combat status unavailable")?
            .in_fight;
        let at = tile(client.world_spatial().actor_position)?;
        let entities = client
            .world_entities()
            .ok_or("M07 occupant observations unavailable")?;
        if let Some(occupant) = entities.others().find(|entity| {
            tile(entity.position).is_ok_and(|position| {
                position.floor == at.floor
                    && unsafe_actor_distance(
                        entity.kind,
                        position.x.abs_diff(at.x).max(position.y.abs_diff(at.y)),
                        clear_approach,
                        in_fight,
                    )
            })
        }) {
            return Err(format!(
                "M07 fixture unsafe at {at:?}: {:?} {:?} at {:?}",
                occupant.kind, occupant.entity, occupant.position
            )
            .into());
        }
        if !in_fight {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("M07 combat lock did not expire at the fixed position".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}

struct LandingOccupancy {
    position: ActorPosition,
    own: [u8; 16],
    actors: BTreeSet<EntityRef>,
}

impl LandingOccupancy {
    fn new(
        client: &oteryn_dev_client::DevClientSession,
        position: ActorPosition,
    ) -> TestResult<Self> {
        let entities = client
            .world_entities()
            .ok_or("M07 landing occupant observations unavailable")?;
        let actors = entities
            .others()
            .filter(|entity| {
                entity.position == position && unsafe_actor_distance(entity.kind, 0, false, false)
            })
            .map(|entity| entity.entity)
            .collect();
        Ok(Self {
            position,
            own: *entities.own_identity(),
            actors,
        })
    }

    fn observe(&mut self, delta: &WorldSpatialEntitiesDelta, sequence: u64) -> TestResult {
        for entity in &delta.leave {
            self.actors.remove(entity);
        }
        for entity in delta.enter.iter().chain(&delta.update) {
            if entity.entity.identity != self.own
                && entity.position == self.position
                && unsafe_actor_distance(entity.kind, 0, false, false)
            {
                self.actors.insert(entity.entity);
            } else {
                self.actors.remove(&entity.entity);
            }
        }
        if delta.actor_position == self.position && !self.actors.is_empty() {
            return Err(format!(
                "M07 landing occupied: sequence={sequence} occupants={:?}",
                self.actors
            )
            .into());
        }
        Ok(())
    }
}

fn audit_ascent_events(
    client: &mut oteryn_dev_client::DevClientSession,
    before: ActorPosition,
    expected: ActorPosition,
    movement: &mut Option<u64>,
    occupancy: &mut LandingOccupancy,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    for event in client.take_events() {
        capacity.observe_unchanged_event(&event)?;
        match event {
            SessionEvent::WorldSpatialEntities(delta) => {
                let position = delta.value.actor_position;
                occupancy.observe(&delta.value, delta.server_sequence)?;
                match *movement {
                    None if position == expected => *movement = Some(delta.server_sequence),
                    None if position == before => {}
                    Some(_) if position == expected => {}
                    _ => return Err(format!("M07 unexpected movement: {delta:?}").into()),
                }
            }
            SessionEvent::WorldMapSnapshot(snapshot) if movement.is_some() => {
                let origin = snapshot.value.header.origin;
                if origin.x != expected.x
                    || origin.y != expected.y
                    || origin.floor != expected.floor
                {
                    return Err(format!(
                        "M07 map publication did not show the landing: sequence={} origin={origin:?}",
                        snapshot.server_sequence
                    ).into());
                }
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_)
            | SessionEvent::QuestLog(_) => {
                return Err(format!("M07 unexpected side effect: {event:?}").into());
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, full: bool, client: bool) {
    let started = std::time::Instant::now();
    let result = verdict::observe(async {
        let journey = verify_ascent(clients).await;
        let cleanup = release_row_characters(clients).await;
        journey.and(cleanup)
    })
    .await;
    let (status, details) = match result {
        Ok(()) => ("PASS", "rope-ascent-spatial-relogin-and-raw-replay".into()),
        Err(error) => ("FAIL", error.to_string()),
    };
    for (suffix, selected) in [("full", full), ("client", client)] {
        if selected {
            evidence(&format!(
                "SEAM_EVIDENCE e2e_all scenario=M07.{suffix} status={status} seconds={:.3} evidence={details}",
                started.elapsed().as_secs_f64(),
            ));
        }
    }
}

fn write_capture(directory: &std::path::Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write as _;
    std::fs::File::create_new(directory.join(name))?.write_all(bytes)?;
    Ok(())
}

async fn run_replay(
    directory: &std::path::Path,
    expected: [(&str, &[u8]); 3],
    session: &[u8; 16],
) -> TestResult {
    let check_capture = || -> TestResult {
        for (name, bytes) in expected {
            if std::fs::read(directory.join(name))? != bytes {
                return Err(format!("M07 capture changed after recording: {name}").into());
            }
        }
        Ok(())
    };
    check_capture()?;
    const TEST: &str = "play::e2e_m07::m07_rope_ascent_native_replay";
    let binary = required("NODE_BOOT_M07_REPLAY_BIN")?;
    let capture = directory.to_path_buf();
    let session = serde_json::to_string(session)?;
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(binary)
            .args(["--ignored", "--exact", "--nocapture", TEST])
            .env("M07_REPLAY_CAPTURE", capture)
            .env("M07_REPLAY_SESSION", session)
            .output()
    })
    .await??;
    check_capture()?;
    let mut log = output.stdout;
    log.extend_from_slice(&output.stderr);
    write_capture(directory, "replay.log", &log)?;
    let log = String::from_utf8(log)?;
    if !output.status.success()
        || !log
            .lines()
            .any(|line| line == format!("test {TEST} ... ok"))
        || !log
            .lines()
            .any(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
    {
        return Err(format!("M07 native replay failed: {:?}/replay.log", directory).into());
    }
    evidence(&format!(
        "M07_REPLAY status=PASS test={TEST} log={:?}",
        directory.join("replay.log")
    ));
    Ok(())
}

async fn verify_ascent(clients: &SeamClients<'_>) -> TestResult {
    let capture_parent = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let capture_directory = capture_directory(&capture_parent)?;
    evidence(&format!("M07_CAPTURE directory={capture_directory:?}"));
    let bundle = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bundle.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut spots = Vec::new();
    let layout = oteryn_world_bundle::bundle::visit(&bundle, |manifest, sector| {
        for map_tile in sector.tiles {
            if (map_tile.x, map_tile.y, sector.floor) != (ROPE_SPOT.x, ROPE_SPOT.y, ROPE_SPOT.floor)
            {
                continue;
            }
            for (ordinal, item) in map_tile
                .items
                .iter()
                .filter(|item| item.depth == 0)
                .enumerate()
            {
                let Some(appearance) =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key)
                else {
                    continue;
                };
                if [
                    386, 421, 7762, 12202, 12936, 14238, 17238, 21965, 21966, 21967, 21968, 23363,
                    12935,
                ]
                .contains(&appearance)
                {
                    spots.push((
                        TilePos {
                            x: map_tile.x,
                            y: map_tile.y,
                            floor: sector.floor,
                        },
                        u8::try_from(ordinal).map_err(|_| {
                            oteryn_world_bundle::Error::Limit("M07 placement ordinal".into())
                        })?,
                    ));
                }
            }
        }
        Ok(())
    })?;
    let identity = character_prep::dedicated_character(
        clients,
        "NODE_BOOT_M07_CLIENT_ACCOUNT",
        "Rope Capture Tester",
    )
    .await?;
    let clients = &identity.clients(clients);
    let character = clients.characters.first().ok_or("M07 character missing")?;
    let recording = oteryn_dev_client::WireCapture::default();
    let mut client = connect_character_with_capture(clients, 0xa7, 0, recording.clone()).await?;
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let level: i64 = sqlx::query_scalar(
        "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    if level != 1 {
        return Err(format!("M07 expected a level-1 admission, got {level}").into());
    }
    let before_committed = committed_inventory(&mut database, character).await?;
    if before_committed.as_array().is_none_or(Vec::is_empty) {
        return Err("M07 committed carried inventory is empty".into());
    }
    let (expected_capacity, carried) = expected_capacity(&before_committed)?;
    let mut capacity =
        harness_support::capacity_baseline(&mut client, expected_capacity, carried).await?;
    let unsafe_tiles: BTreeSet<_> = layout
        .spawns
        .sources
        .iter()
        .flat_map(|source| {
            source.points.iter().map(|point| TilePos {
                x: point.x,
                y: point.y,
                floor: source.floor,
            })
        })
        .collect();
    let from = tile(client.world_spatial().actor_position)?;
    if from != TOWN {
        return Err(format!("M07 fresh fixture must start at {TOWN:?}, got {from:?}").into());
    }
    let [(spot, ordinal)] = spots.as_slice() else {
        return Err("M07 fixed authored rope spot missing or ambiguous".into());
    };
    let (spot, ordinal) = (*spot, *ordinal);
    let path = route_work(&mut client, move || {
        route_avoiding(
            world,
            from,
            |at| at == spot,
            |at| !unsafe_tiles.contains(&at),
        )
        .ok_or_else(|| "M07 fixed authored rope spot is unreachable".to_owned())
    })
    .await?;
    // https://www.tibiawiki.com.br/wiki/Rope describes using a rope to climb out of a hole.
    // Crystal 201189f8 supplies this authored spot's south landing.
    let expected = ActorPosition {
        x: 32496,
        y: 32084,
        floor: 8,
    };
    capacity.observe_unchanged_events(client.take_events())?;
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let planned = destination(world, from, direction).ok_or("M07 route edge missing")?;
        harness_support::route_step(&mut client, direction, from, planned).await?;
        verdict::Harness::global().progress("M07 approach");
        capacity.observe_unchanged_events(client.take_events())?;
    }
    require_safe_position(&mut client, true).await?;
    let before = client.world_spatial().actor_position;
    evidence(&format!(
        "M07_APPROACH position={before:?} spot={spot:?} nearby_creatures=0 in_fight=false"
    ));
    if tile(before)? != ROPE_SPOT {
        return Err(
            format!("M07 approach did not finish on the fixed rope spot: {before:?}").into(),
        );
    }
    let index = provisioning::item_index()?;
    let reference = provisioning::item_reference(&index, 3003)?;
    let before_inventory = client
        .inventory()
        .ok_or("M07 inventory unavailable")?
        .clone();
    let ropes = before_inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == reference)
        .collect::<Vec<_>>();
    let [rope] = ropes.as_slice() else {
        return Err("M07 requires exactly one naturally admitted rope handle".into());
    };
    if rope.appearance_id != 3003 || rope.count.get() != 1 {
        return Err(format!("M07 unexpected rope projection: {rope:?}").into());
    }
    let key = crate::map::view::placement_key(spot, ordinal).ok_or("M07 placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(rope.handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(|error| format!("M07 rope intent: {error:?}"))?;
    capacity.observe_unchanged_events(client.take_events())?;
    let mut occupancy = LandingOccupancy::new(&client, expected)?;
    let (server_boundary, client_boundary) = recording.boundary();
    let before_sequence = client.last_server_sequence();
    verdict::Harness::global().progress("M07 rope use");
    evidence(&format!(
        "M07_USE spot={spot:?} from={before:?} expected={expected:?}"
    ));
    let result = client.session_mut().world_context_use(&payload).await?;
    let disposition = decode_use_result(&result.payload);
    if result.status != CommandStatus::Accepted
        || !matches!(disposition, Ok(UseDisposition::Committed))
    {
        return Err(format!(
            "M07 rope ascent refused: command_id={} server_sequence={} spot={spot:?} status={:?} disposition={disposition:?}",
            result.command_id, result.server_sequence, result.status
        )
        .into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut move_sequence = None;
    loop {
        audit_ascent_events(
            &mut client,
            before,
            expected,
            &mut move_sequence,
            &mut occupancy,
            &mut capacity,
        )?;
        if move_sequence.is_some()
            && client
                .session_mut()
                .world_map_snapshot()
                .is_some_and(|map| {
                    map.header.origin.x == expected.x
                        && map.header.origin.y == expected.y
                        && map.header.origin.floor == expected.floor
                })
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("M07 spatial delta deadline".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    let move_sequence = move_sequence.ok_or("M07 landing publication missing")?;
    if move_sequence <= result.server_sequence || client.world_spatial().actor_position != expected
    {
        return Err("M07 session does not show the expected landing".into());
    }
    if client.inventory() != Some(&before_inventory) {
        return Err("M07 rope use changed the inventory".into());
    }
    let after_sequence = client.last_server_sequence();
    let (server, commands) = recording.finish().ok_or("M07 raw capture overflowed")?;
    let original_session = client.join_snapshot().game_session_id;
    evidence(&format!(
        "M07_WIRE session={} command={} result_sequence={} move_sequence={}",
        uuid_text(original_session.as_bytes()),
        result.command_id,
        result.server_sequence,
        move_sequence,
    ));
    let metadata = serde_json::to_vec(&serde_json::json!({
        "character": character,
        "server_boundary": server_boundary,
        "client_boundary": client_boundary,
        "before_sequence": before_sequence,
        "after_sequence": after_sequence,
    }))?;
    let files = [
        ("server.bin", server.as_slice()),
        ("commands.bin", commands.as_slice()),
        ("replay.json", metadata.as_slice()),
    ];
    for (name, bytes) in files {
        write_capture(&capture_directory, name, bytes)?;
    }
    require_safe_position(&mut client, false).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    audit_ascent_events(
        &mut client,
        before,
        expected,
        &mut Some(move_sequence),
        &mut occupancy,
        &mut capacity,
    )?;
    drop(client);
    let mut relog = connect_character(clients, 0xa7, 0).await?;
    let saved: (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id = encode($1, 'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    if saved != (expected.x, expected.y, expected.floor) {
        return Err(format!("M07 committed landing mismatch: {saved:?}").into());
    }
    if relog.join_snapshot().game_session_id == original_session
        || relog.world_spatial().actor_position != expected
        || relog.inventory().map(inventory_signature)
            != Some(inventory_signature(&before_inventory))
        || committed_inventory(&mut database, character).await? != before_committed
    {
        return Err("M07 relog did not retain the landing and carried rope".into());
    }
    evidence(&format!(
        "M07_CHECK relog landing={expected:?} rope_count=1 inventory=exact"
    ));
    let mut relog_capacity =
        harness_support::capacity_baseline(&mut relog, expected_capacity, carried).await?;
    let mut relog_occupancy = LandingOccupancy::new(&relog, expected)?;
    require_safe_position(&mut relog, false).await?;
    harness_support::asserted_logout(&mut relog, clients.url).await?;
    audit_ascent_events(
        &mut relog,
        expected,
        expected,
        &mut Some(move_sequence),
        &mut relog_occupancy,
        &mut relog_capacity,
    )?;
    run_replay(&capture_directory, files, original_session.as_bytes()).await
}

#[test]
fn m07_audit_capture_directory_is_private_and_fresh() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let first = capture_directory(&std::env::temp_dir())?;
    let second = capture_directory(&std::env::temp_dir())?;
    let name = "m07-wire.bin";
    std::fs::write(first.join(name), b"stale")?;
    assert_eq!(
        std::fs::metadata(&second)?.permissions().mode() & 0o777,
        0o700
    );
    assert_ne!(first, second);
    assert!(!second.join(name).exists());
    std::fs::remove_dir_all(first)?;
    std::fs::remove_dir(second)?;
    Ok(())
}

#[test]
fn m07_audit_occupied_landing_fails() {
    for kind in [EntityKind::Creature, EntityKind::Npc, EntityKind::Player] {
        assert!(unsafe_actor_distance(kind, 0, false, false));
    }
    assert!(!unsafe_actor_distance(
        EntityKind::Creature,
        3,
        false,
        false
    ));
    assert!(unsafe_actor_distance(EntityKind::Creature, 3, true, false));
}

#[test]
fn m07_audit_first_landing_rejects_an_unchanged_occupant() {
    let position = ActorPosition {
        x: 32496,
        y: 32084,
        floor: 8,
    };
    let occupant = EntityRef {
        identity: [9; 16],
        generation: 1,
    };
    let mut occupancy = LandingOccupancy {
        position,
        own: [7; 16],
        actors: BTreeSet::from([occupant]),
    };
    let mut frame = WorldSpatialEntitiesDelta {
        content_generation: [0; 32],
        actor_position: position,
        enter: vec![],
        update: vec![],
        leave: vec![],
    };
    assert!(occupancy.observe(&frame, 10).is_err());
    frame.leave.push(occupant);
    assert!(occupancy.observe(&frame, 11).is_ok());
}

#[test]
fn m07_audit_journey_keeps_first_attempt_and_fixed_spot() -> TestResult {
    let source = include_str!("client_row_m07.rs");
    let (_, safety) = source
        .split_once("async fn require_safe_position(")
        .ok_or("missing safety check")?;
    let (safety, _) = safety
        .split_once("pub(super) async fn run_packet(")
        .ok_or("missing safety check end")?;
    assert!(
        safety
            .find("unsafe_actor_distance(")
            .ok_or("missing occupancy check")?
            < safety
                .find("return Ok(());")
                .ok_or("missing safety success")?
    );
    let (_, journey) = source
        .split_once("async fn verify_ascent(")
        .ok_or("missing journey")?;
    let (journey, _) = journey
        .split_once("\n#[test]")
        .ok_or("missing journey end")?;
    assert!(journey.contains("!= (ROPE_SPOT.x, ROPE_SPOT.y, ROPE_SPOT.floor)"));
    assert!(journey.contains("let [(spot, ordinal)] = spots.as_slice()"));
    assert!(!journey.contains("world.enterable(landing)"));
    assert!(
        journey
            .contains("harness_support::route_step(&mut client, direction, from, planned).await?;")
    );
    assert!(!journey.contains("connection_reset"));
    assert!(!journey.contains("logout_retrying_busy"));
    assert!(!journey.contains("preparation.connect("));
    assert!(journey.contains(r#"required("E2E_ALL_CAPTURE_DIR")?"#));
    assert!(journey.contains("require_safe_position(&mut client, false).await?;"));
    assert!(journey.contains("require_safe_position(&mut relog, false).await?;"));
    assert!(journey.contains("run_replay(&capture_directory, files, original_session.as_bytes())"));
    Ok(())
}
