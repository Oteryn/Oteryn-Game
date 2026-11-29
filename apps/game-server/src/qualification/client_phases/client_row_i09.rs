//! CLIENT-I09: rotate compiled, fixed chair 2358 through the client Rotate menu and observe the
//! domain-17 map delta that reports chair 2359. The replay owner is `oteryn-session`:
//! `crates/session/src/map_transport.rs::apply` decodes and validates the delta and queues the
//! client-visible `SessionEvent::WorldMap`; `Session::take_events` exposes it to the native client.
use super::*;
#[cfg(feature = "qualification-i09")]
use oteryn_dev_client::{
    DevClientSession,
    world_interaction::{self, Action, Command, Selection, Target},
};
#[cfg(feature = "qualification-i09")]
use oteryn_protocol_oteryn::world_map::{self, MapDefinition, MapOrigin};
#[cfg(feature = "qualification-i09")]
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

#[cfg(feature = "qualification-i09")]
const BEFORE: &str = "oteryn:item.tibia.i2358";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::indexed_timeout(
        Duration::from_secs(360),
        verdict::observe(oteryn_dev_client::with_qualification_transcript(
            oteryn_dev_client::with_qualification_command_transcript(journey(clients)),
        )),
    )
    .await;
    match result {
        Ok(Ok(())) => evidence(
            "SEAM_EVIDENCE e2e_capture scenario=I09.client status=CAPTURED evidence=domain-17-original-received-frames",
        ),
        Ok(Err(error)) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=I09.client status=FAIL evidence={}",
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-")
        )),
        Err(_) => evidence(
            "SEAM_EVIDENCE e2e_all scenario=I09.client status=FAIL evidence=journey-timeout",
        ),
    }
}

#[cfg(feature = "qualification-i09")]
fn capture(directory: &Path, name: &str, bytes: &[u8]) -> TestResult {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join(name))?;
    std::io::Write::write_all(&mut file, bytes)?;
    Ok(())
}

// Only command-result frames carry a command ID and status on the wire.
#[cfg(feature = "qualification-i09")]
fn capture_envelopes(root: &Path, name: &str, mut transcript: &[u8], session: &str) -> TestResult {
    use oteryn_protocol_oteryn::{
        FrameLength, MessageType, decode_command_result, decode_wire_envelope,
    };

    let mut envelopes = Vec::new();
    while !transcript.is_empty() {
        let length =
            FrameLength::from_prefix(transcript.get(..4).ok_or("short I09 frame prefix")?)?;
        let end = 4 + length.get() as usize;
        let wire = decode_wire_envelope(transcript.get(4..end).ok_or("short I09 frame")?)?;
        let sequence = wire.server_sequence();
        let (command_id, status) = if wire.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(wire.payload())?;
            (reply.command_id, reply.status as u32)
        } else {
            (0, 0)
        };
        envelopes.push(serde_json::json!({
            "command_id": command_id,
            "game_session_id": session,
            "payload": wire.payload(),
            "server_sequence": sequence,
            "status": status,
        }));
        transcript = &transcript[end..];
    }
    capture(root, name, &serde_json::to_vec(&envelopes)?)
}

#[cfg(not(feature = "qualification-i09"))]
async fn journey(_: &SeamClients<'_>) -> TestResult {
    Err("I09.client requires the native qualification-i09 build".into())
}

#[cfg(feature = "qualification-i09")]
async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let capture_root = required("E2E_ALL_CAPTURE_DIR")?;
    let capture_root = Path::new(&capture_root);
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let at = TilePos {
        x: 32355,
        y: 32206,
        floor: -7,
    };
    if world.facts().house_id(at).is_some() {
        return Err("fixed chair 2358 belongs to a house".into());
    }
    let mut ordinal = None;
    let bundle = oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        for tile in sector.tiles {
            if (tile.x, tile.y, sector.floor) != (at.x, at.y, at.floor) {
                continue;
            }
            for (index, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                if manifest.palette[item.palette as usize].key == BEFORE {
                    if ordinal.is_some() {
                        return Err(oteryn_world_bundle::Error::Limit(
                            "ambiguous I09 chair".into(),
                        ));
                    }
                    ordinal = Some(u8::try_from(index).map_err(|_| {
                        oteryn_world_bundle::Error::Limit("I09 furniture ordinal".into())
                    })?);
                }
            }
        }
        Ok(())
    })?;
    let ordinal = ordinal.ok_or("compiled I09 tile omitted fixed chair 2358")?;
    let definitions = provisioning::item_index()?;
    let expected = provisioning::item_reference(&definitions, 2359)?;
    let approach = TilePos { x: 32356, ..at };
    let (aruda_home, aruda_radius) = aruda_wander_area(&bundle.npcs)?;
    let path = approach_route(world, approach, aruda_home, aruda_radius)?;
    evidence(&format!(
        "I09_ROUTE_ASSERTION steps={} start={TOWN:?} approach={approach:?} aruda={aruda_home:?} radius={aruda_radius}",
        path.len()
    ));
    let mut client = connect_world(clients, 0xc9).await?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let initial_capacity = committed_capacity(&mut database, clients.characters[1]).await?;
    await_capacity("initial", &mut client, initial_capacity).await?;
    require_actor_tile(tile(client.world_spatial().actor_position)?, TOWN)?;
    walk_once(&mut client, world, &path).await?;
    if tile(client.world_spatial().actor_position)? != approach {
        return Err("I09 arrived outside the fixed chair approach".into());
    }
    probe_chair_collision(&mut client, world, approach, at).await?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(
        &crate::map::view::placement_key(at, ordinal)
            .ok_or("chair placement")?
            .to_be_bytes(),
    );
    let target = oteryn_protocol_oteryn::world_spatial::ActorPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    };
    let before = client
        .session_mut()
        .gated_snapshot(world_map::STATE_DOMAIN_WORLD_MAP_VIEW)
        .ok_or("I09 predecessor map snapshot absent")?
        .clone();
    let before_map = world_map::decode_world_map_snapshot(&before.payload)
        .map_err(|error| format!("I09 predecessor decode: {error:?}"))?;
    let original = provisioning::item_reference(&definitions, 2358)?;
    let before_item = before_map
        .tiles
        .iter()
        .find(|tile| tile.position == target)
        .and_then(|tile| {
            tile.items.iter().find(|item| {
                item.origin
                    == (MapOrigin::BaseOrdinal {
                        ordinal,
                        object_revision: 0,
                    })
            })
        })
        .filter(|item| {
            item.definition == MapDefinition::Item(original) && item.appearance_id == 2358
        })
        .ok_or("I09 predecessor omitted original chair at revision 0")?;
    require_unique_chair(&before_map.tiles, target, before_item)?;
    client.take_events();
    let header = before_map.header;
    let command = Command {
        target: Target::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        }),
        action: Action::Use,
        selection: Some(Selection {
            position: target,
            binding: Some((
                header.content_generation,
                header.bundle_digest,
                header.reset_epoch,
            )),
        }),
    };
    let mut unselected = command.clone();
    unselected.selection = None;
    let session = client.session_mut();
    let next = session.next_command_id();
    if world_interaction::send_framed(session, &unselected, true).await? != "Target changed"
        || session.next_command_id() != next
    {
        return Err("I09 missing Rotate selection crossed the production send guard".into());
    }
    evidence("I09_MENU_ASSERTION missing-selection=Target-changed no-command-sent");
    let inventory = client.session_mut().inventory().cloned();
    let actor = client.world_spatial().actor_position;
    let initial_session = client.join_snapshot().game_session_id;
    let (session, started) = client.into_session_parts();
    let (session, proof) =
        oteryn_client::bevy_shell::rotate_live_chair(session, actor, target, ordinal, &command)
            .await?;
    let mut client = DevClientSession::from_session_parts(session, started);
    if client.join_snapshot().game_session_id != initial_session {
        return Err("I09 native rotation changed game sessions".into());
    }
    require_actor_tile(tile(client.world_spatial().actor_position)?, approach)?;
    let use_command_id = proof.command_id;
    let before_use_sequence = proof.before_sequence;
    let use_reply_sequence = proof.reply_sequence;
    let before = proof.predecessor;
    let native_before = world_map::decode_world_map_snapshot(&before.payload)
        .map_err(|error| format!("I09 native USE predecessor decode: {error:?}"))?;
    require_unique_chair(&native_before.tiles, target, before_item)?;
    let delta = proof.delta;
    evidence(
        "I09_MENU_ASSERTION rotate=clicked-public-chair dispatch=live-native feedback=Use-completed displayed=2358-to-2359 session=same",
    );
    let rotated = MapOrigin::BaseOrdinal {
        ordinal,
        object_revision: 1,
    };
    if delta.server_sequence <= use_reply_sequence {
        return Err("I09 chair update did not follow the USE reply".into());
    }
    if delta.base_revision != before.revision {
        return Err("I09 predecessor revision does not match rotation delta".into());
    }
    let rotated_tile = delta
        .value
        .tiles
        .iter()
        .find(|tile| tile.position == target)
        .ok_or("rotation delta omitted target tile")?;
    let item = rotated_tile
        .items
        .iter()
        .find(|item| item.origin == rotated)
        .ok_or("rotation delta omitted revised furniture")?;
    // The client replay selects the revision-1 item from this delta.
    if delta
        .value
        .tiles
        .iter()
        .flat_map(|tile| &tile.items)
        .filter(|item| {
            matches!(
                item.origin,
                MapOrigin::BaseOrdinal {
                    object_revision: 1,
                    ..
                }
            )
        })
        .count()
        != 1
    {
        return Err("I09 rotation delta has ambiguous revision-1 items".into());
    }
    let MapDefinition::Item(definition) = item.definition else {
        return Err("rotated furniture was not an item".into());
    };
    if *item
        != (world_map::MapItem {
            definition: MapDefinition::Item(expected),
            appearance_id: 2359,
            count: 1,
            origin: MapOrigin::BaseOrdinal {
                ordinal,
                object_revision: 1,
            },
            ..*before_item
        })
    {
        return Err(format!(
            "rotation expected definition {expected} and appearance 2359, observed {item:?}"
        )
        .into());
    }
    require_unique_chair(&delta.value.tiles, target, item)?;
    // The native handler refuses the old menu before sending. Exercise the
    // downstream revision guard by resending the original written USE payload.
    let stale_payload = oteryn_dev_client::qualification_written_command_payload(
        use_command_id,
        world_interaction::world_object::COMMAND_TYPE_USE_INTENT,
    )
    .ok_or("I09 original native USE payload missing from command capture")?;
    let stale = client
        .session_mut()
        .world_context_use(&stale_payload)
        .await?;
    let (payload, detail) =
        oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&stale.payload)
            .map_err(|error| format!("I09 stale refusal detail: {error:?}"))?;
    let disposition = world_interaction::world_object::decode_use_result(payload);
    if stale.status != CommandStatus::Accepted
        || disposition != Ok(world_interaction::world_object::UseDisposition::StaleState)
        || detail.is_some()
    {
        return Err(format!("I09 stale Rotate expected Accepted/StaleState, got {stale:?}, {disposition:?}, {detail:?}").into());
    }
    evidence(&format!(
        "I09_STALE_PROBE command_id={} reply_sequence={} disposition=StaleState",
        stale.command_id, stale.server_sequence
    ));
    assert_chair(&mut client, target, item)?;
    probe_chair_collision(&mut client, world, approach, at).await?;
    assert_chair(&mut client, target, item)?;
    let session = client.join_snapshot().game_session_id;
    let position = client.world_spatial().actor_position;
    let initial_id = uuid_text(session.as_bytes());
    require_release_state(&mut database, &initial_id, clients.characters[1], false).await?;
    let logout = client.session_mut().logout().await?;
    require_clean_logout("initial", logout)?;
    require_release_state(&mut database, &initial_id, clients.characters[1], true).await?;
    client
        .session_mut()
        .qualification_require_logout_eof()
        .await?;
    evidence("I09_POSTGRES_ASSERTION clean_logout_release=verified");
    let transcript = oteryn_dev_client::take_qualification_transcript()
        .ok_or("I09 original received frames unavailable")?;
    let commands = oteryn_dev_client::take_qualification_command_transcript()
        .ok_or("I09 original written commands unavailable")?;
    drop(client);
    let (relog_id, relog_transcript) = oteryn_dev_client::with_qualification_transcript(async {
        let mut relogged = connect_world(clients, 0xca).await?;
        await_capacity("relog", &mut relogged, initial_capacity).await?;
        if relogged.join_snapshot().game_session_id == session
            || relogged.world_spatial().actor_position != position
        {
            return Err("I09 relog did not open a new session at the saved position".into());
        }
        assert_chair(&mut relogged, target, item)?;
        if relogged.session_mut().inventory() != inventory.as_ref() {
            return Err("I09 relog changed character inventory".into());
        }
        let relog_session = relogged.join_snapshot().game_session_id;
        let relog_id = uuid_text(relog_session.as_bytes());
        let cleanup = relogged.session_mut().logout().await?;
        require_clean_logout("relog", cleanup)?;
        require_release_state(&mut database, &relog_id, clients.characters[1], true).await?;
        relogged
            .session_mut()
            .qualification_require_logout_eof()
            .await?;
        let transcript = oteryn_dev_client::take_qualification_transcript()
            .ok_or("I09 original relog frames unavailable")?;
        Ok::<_, Box<dyn std::error::Error>>((relog_id, transcript))
    })
    .await?;
    let (observer_id, observer_transcript, observer_capacity) =
        oteryn_dev_client::with_qualification_transcript(async {
            if clients.accounts[0] == clients.accounts[1]
                || clients.characters[0] == clients.characters[1]
            {
                return Err("I09 public observer must use a distinct account and character".into());
            }
            let mut observer = connect_character(clients, 0xcb, 0).await?;
            let observer_capacity =
                committed_capacity(&mut database, clients.characters[0]).await?;
            await_capacity("observer", &mut observer, observer_capacity).await?;
            let observer_id = uuid_text(observer.join_snapshot().game_session_id.as_bytes());
            if observer_id == initial_id || observer_id == relog_id {
                return Err("I09 public observer reused the rotating character's session".into());
            }
            require_release_state(&mut database, &observer_id, clients.characters[0], false)
                .await?;
            require_actor_tile(tile(observer.world_spatial().actor_position)?, TOWN)?;
            walk_once(&mut observer, world, &path).await?;
            require_actor_tile(tile(observer.world_spatial().actor_position)?, approach)?;
            assert_chair(&mut observer, target, item)?;
            let logout = observer.session_mut().logout().await?;
            require_clean_logout("observer", logout)?;
            require_release_state(&mut database, &observer_id, clients.characters[0], true).await?;
            observer
                .session_mut()
                .qualification_require_logout_eof()
                .await?;
            let transcript = oteryn_dev_client::take_qualification_transcript()
                .ok_or("I09 original public observer frames unavailable")?;
            Ok::<_, Box<dyn std::error::Error>>((observer_id, transcript, observer_capacity))
        })
        .await?;
    let binding = format!(
        "{initial_id} {before_use_sequence} {} {} {} {} {} {relog_id} {observer_id}",
        use_command_id,
        use_reply_sequence,
        delta.server_sequence,
        logout.command_id,
        logout.result_server_sequence
    );
    capture(capture_root, "i09-original-frames.bin", &transcript)?;
    capture(
        capture_root,
        "i09-capacity-oracle.txt",
        format!(
            "{} {} {} {}\n",
            initial_capacity.capacity,
            initial_capacity.free,
            observer_capacity.capacity,
            observer_capacity.free
        )
        .as_bytes(),
    )?;
    capture(capture_root, "i09-original-commands.bin", &commands)?;
    capture(capture_root, "i09-relog-frames.bin", &relog_transcript)?;
    capture_envelopes(capture_root, "i09-envelopes.json", &transcript, &initial_id)?;
    capture_envelopes(
        capture_root,
        "i09-relog-envelopes.json",
        &relog_transcript,
        &relog_id,
    )?;
    capture(
        capture_root,
        "i09-observer-frames.bin",
        &observer_transcript,
    )?;
    capture_envelopes(
        capture_root,
        "i09-observer-envelopes.json",
        &observer_transcript,
        &observer_id,
    )?;
    capture(capture_root, "i09-binding.txt", binding.as_bytes())?;
    capture(
        capture_root,
        "i09-expected.txt",
        format!(
            "{} {} {} {} {} {} {} {} {} {} {} {}\n",
            delta.base_revision,
            delta.new_revision,
            delta.server_sequence,
            definition,
            item.appearance_id,
            target.x,
            target.y,
            target.floor,
            ordinal,
            position.x,
            position.y,
            position.floor
        )
        .as_bytes(),
    )?;
    evidence(&format!("I09_ORIGINAL_FRAME_BINDING {binding}"));
    Ok(())
}

#[cfg(feature = "qualification-i09")]
fn aruda_wander_area(npcs: &oteryn_world_bundle::npc::Table) -> TestResult<(TilePos, u16)> {
    use oteryn_gameplay_npc::npc_actor::NpcWalkBook;

    const ARUDA: &str = "oteryn:npc.aruda";
    let npc = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == ARUDA)
        .ok_or("I09 Aruda missing from the pinned world bundle")?;
    let [placement] = npc.placements.as_slice() else {
        return Err("I09 expected one Aruda placement in the pinned world bundle".into());
    };
    let home = TilePos {
        x: placement.x,
        y: placement.y,
        floor: placement.floor,
    };
    let staged = std::path::PathBuf::from(required("NODE_BOOT_NPC_DATA")?);
    let digest = std::fs::read_to_string(staged.join("PROJECT_SHA256"))?;
    let catalogue =
        crate::content::load_data_only_npc_catalogue(&staged.join("content/world"), digest.trim())?;
    let model = catalogue.service_model_for_project()?;
    let walks = NpcWalkBook::from_catalogue(&catalogue, &model)
        .map_err(|error| format!("I09 pinned NPC walk profiles: {error:?}"))?;
    let radius = walks
        .profile(ARUDA)
        .ok_or("I09 Aruda has no pinned walk profile")?
        .radius_tiles;
    Ok((home, radius))
}

#[cfg(feature = "qualification-i09")]
fn outside_wander_area(cell: TilePos, home: TilePos, radius: u16) -> bool {
    cell.floor != home.floor || cell.x.abs_diff(home.x).max(cell.y.abs_diff(home.y)) > radius
}

#[cfg(feature = "qualification-i09")]
fn approach_route(
    world: &BundleWorld,
    approach: TilePos,
    aruda_home: TilePos,
    aruda_radius: u16,
) -> TestResult<Vec<StepDirection>> {
    route_avoiding(
        world,
        TOWN,
        |cell| cell == approach,
        |cell| outside_wander_area(cell, aruda_home, aruda_radius),
    )
    .ok_or_else(|| {
        "I09 no route to the fixed public chair approach outside Aruda's wander area".into()
    })
}

#[cfg(feature = "qualification-i09")]
#[test]
fn i09_fixed_approach_route_excludes_arudas_wander_area() -> TestResult {
    let Some(bundle) = std::env::var_os("OTERYN_I09_ROUTE_TEST_BUNDLE") else {
        return Ok(());
    };
    let bytes = std::fs::read(bundle)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&v7(0x03, 0x01))?,
        ChannelId::decode(&v7(0x03, 0x02))?,
    )?;
    let bundle = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let (home, radius) = aruda_wander_area(&bundle.npcs)?;
    assert_eq!(
        home,
        TilePos {
            x: 32368,
            y: 32214,
            floor: -7
        }
    );
    let refused = TilePos { x: 32369, ..home };
    assert!(!outside_wander_area(refused, home, radius));
    let approach = TilePos {
        x: 32356,
        y: 32206,
        floor: -7,
    };
    let mut cell = TOWN;
    for dir in approach_route(world, approach, home, radius)? {
        cell = destination(world, cell, dir).ok_or("I09 route has no landing")?;
        assert!(
            outside_wander_area(cell, home, radius),
            "I09 route entered Aruda's wander area at {cell:?} (radius {radius})"
        );
    }
    assert_eq!(cell, approach);
    Ok(())
}

#[cfg(feature = "qualification-i09")]
fn assert_chair(
    client: &mut oteryn_dev_client::DevClientSession,
    target: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    expected: &world_map::MapItem,
) -> TestResult {
    let snapshot = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("I09 verification map absent")?;
    require_unique_chair(&snapshot.tiles, target, expected)
}

#[cfg(feature = "qualification-i09")]
fn require_unique_chair(
    tiles: &[world_map::MapTile],
    target: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    expected: &world_map::MapItem,
) -> TestResult {
    let MapOrigin::BaseOrdinal { ordinal, .. } = expected.origin else {
        return Err("I09 expected chair has no placement ordinal".into());
    };
    let mut matching_tiles = tiles.iter().filter(|tile| tile.position == target);
    let tile = matching_tiles.next().ok_or("I09 chair tile absent")?;
    if tile.more || matching_tiles.next().is_some() || expected.count != 1 {
        return Err("I09 requires a complete tile stack and a single chair item".into());
    }
    let mut chairs = tile.items.iter()
        .filter(|item| matches!(item.appearance_id, 2358..=2361)
            || matches!(item.origin, MapOrigin::BaseOrdinal { ordinal: actual, .. } if actual == ordinal));
    if chairs.next() != Some(expected) || chairs.next().is_some() {
        return Err(
            "I09 map must show exactly one chair at the expected placement and revision".into(),
        );
    }
    Ok(())
}

fn require_clean_logout(phase: &str, outcome: oteryn_dev_client::LogoutOutcome) -> TestResult {
    if outcome.status != CommandStatus::Accepted || outcome.result != Some(LogoutResult::Accepted) {
        evidence(&format!(
            "I09_REFUSAL phase={phase} command_id={} server_sequence={} result={:?}",
            outcome.command_id, outcome.result_server_sequence, outcome.result
        ));
        return Err(format!("I09 {phase} first logout refused: {outcome:?}").into());
    }
    Ok(())
}

#[cfg(feature = "qualification-i09")]
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;

#[cfg(feature = "qualification-i09")]
async fn committed_capacity(
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
) -> TestResult<InventoryCapacity> {
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT level, coalesce(b.vocation,'none') FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING (character_id)
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut *database)
    .await?;
    // Global common rookie baseline of 600 oz (ITEM-LOOP-1, D1199; Formulae 1205374).
    if level != 1 || vocation != "sorcerer" {
        return Err(format!(
            "I09 capacity fixture must be a level-1 Sorcerer, got {level}/{vocation}"
        )
        .into());
    }
    let items: Vec<(String, String, String)> = sqlx::query_as(
        "WITH RECURSIVE edges AS (
           SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries
           UNION SELECT item_instance_id,parent_item_instance_id FROM game_item_nested_entries
         ), carried(id) AS (
           (SELECT item_instance_id FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
           UNION SELECT item_instance_id FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
           UNION SELECT e.item_instance_id FROM game_item_character_inbox_locations p
             JOIN game_item_instances i USING (item_instance_id) JOIN edges e ON e.parent_item_instance_id=i.item_instance_id
            WHERE p.character_id=encode($1,'hex')::uuid AND i.definition_production_key='oteryn:item.tibia.i23721')
           UNION SELECT e.item_instance_id FROM carried c JOIN edges e ON e.parent_item_instance_id=c.id
         ) SELECT definition_production_key, definition_revision_ref, quantity::text
             FROM carried JOIN game_item_instances i ON i.item_instance_id=carried.id",
    ).bind(character.as_slice()).fetch_all(&mut *database).await?;
    if items.is_empty() {
        return Err("I09 committed starter inventory missing".into());
    }
    // Read the pinned reference item records independently of the capacity producer.
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/items/definitions");
    let mut weights = std::collections::BTreeMap::new();
    for name in [
        "starting-loadout-profiles.json",
        "spell-native-profiles.json",
    ] {
        let document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(content.join(name))?)?;
        for record in document["records"]
            .as_array()
            .ok_or("I09 reference item records missing")?
        {
            let definition = &record["production_definition"];
            let weight = &record["semantics"]["physical"]["value"]["weight"];
            if let (Some(key), Some(revision), Some(weight)) = (
                definition["production_key"].as_str(),
                definition["revision_ref"].as_str(),
                weight["value"].as_u64(),
            ) {
                weights.insert((key.to_owned(), revision.to_owned()), weight);
            }
        }
    }
    let mut carried = 0_u64;
    for (key, revision, count) in items {
        let weight = weights
            .get(&(key.clone(), revision))
            .ok_or_else(|| format!("I09 reference weight missing for {key}"))?;
        carried = carried
            .checked_add(
                weight
                    .checked_mul(count.parse()?)
                    .ok_or("I09 item weight overflow")?,
            )
            .ok_or("I09 carried weight overflow")?;
    }
    let free = 60_000_u64
        .checked_sub(carried)
        .ok_or("I09 starter kit exceeds capacity")?;
    Ok(InventoryCapacity {
        capacity: 60_000,
        free: u32::try_from(free)?,
    })
}

#[cfg(feature = "qualification-i09")]
async fn await_capacity(
    phase: &str,
    client: &mut oteryn_dev_client::DevClientSession,
    expected: InventoryCapacity,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::InventoryCapacity(capacity) = event {
                if capacity.value != expected {
                    return Err(format!(
                        "I09 {phase} first capacity at sequence {} expected {expected:?}, got {:?}",
                        capacity.server_sequence, capacity.value
                    )
                    .into());
                }
                evidence(&format!(
                    "I09_CAPACITY_ASSERTION phase={phase} server_sequence={} capacity={} free={}",
                    capacity.server_sequence, capacity.value.capacity, capacity.value.free
                ));
                return Ok(());
            }
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!("I09 {phase} first inventory capacity frame missing").into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(250)))
            .await?;
    }
}

#[cfg(feature = "qualification-i09")]
async fn require_release_state(
    database: &mut sqlx::PgConnection,
    session: &str,
    character: [u8; 16],
    terminal: bool,
) -> TestResult {
    let (state, transport, no_loss): (i16, bool, bool) = sqlx::query_as(
        "SELECT session_state, current_transport_ref IS NOT NULL,
                control_loss_epoch IS NULL AND original_grace_deadline IS NULL
         FROM game_durability_reconnect_sessions
         WHERE game_session_id=$1::text::uuid AND character_id=encode($2,'hex')::uuid",
    )
    .bind(session)
    .bind(character.as_slice())
    .fetch_one(database)
    .await?;
    check_release_state((state, transport, no_loss), terminal)
}

fn check_release_state(state: (i16, bool, bool), terminal: bool) -> TestResult {
    let expected = if terminal {
        (3, false, true)
    } else {
        (2, true, true)
    };
    if state != expected {
        return Err(
            format!("I09 session release expected {expected:?}, observed {state:?}").into(),
        );
    }
    Ok(())
}

fn require_actor_tile(actual: TilePos, expected: TilePos) -> TestResult {
    if actual != expected {
        return Err(format!("I09 route expected {expected:?}, observed {actual:?}").into());
    }
    Ok(())
}

#[cfg(feature = "qualification-i09")]
async fn probe_chair_collision(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    approach: TilePos,
    chair: TilePos,
) -> TestResult {
    for (from, direction, to) in [
        (approach, StepDirection::West, chair),
        (chair, StepDirection::East, approach),
    ] {
        require_actor_tile(tile(client.world_spatial().actor_position)?, from)?;
        if destination(world, from, direction) != Some(to) {
            return Err("I09 fixed chair collision probe has invalid landing".into());
        }
        walk_once(client, world, &[direction]).await?;
        require_actor_tile(tile(client.world_spatial().actor_position)?, to)?;
    }
    Ok(())
}

#[cfg(feature = "qualification-i09")]
async fn walk_once(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    let mut from = tile(client.world_spatial().actor_position)?;
    for &direction in path {
        require_actor_tile(tile(client.world_spatial().actor_position)?, from)?;
        let expected =
            destination(world, from, direction).ok_or("I09 route step has no landing")?;
        let outcome = client.step(direction).await?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != expected
        {
            evidence(&format!(
                "I09_REFUSAL phase=walk command_id={} server_sequence={} status={:?} disposition={:?}",
                outcome.command_id,
                outcome.result_server_sequence,
                outcome.status,
                outcome.disposition
            ));
            return Err(format!(
                "I09 first step {direction:?} from {from:?} to {expected:?} failed: {outcome:?}"
            )
            .into());
        }
        // Honor the committed movement cadence before sending the next action.
        if outcome.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                .await?;
        }
        require_actor_tile(tile(client.world_spatial().actor_position)?, expected)?;
        from = expected;
        client.take_events();
        verdict::Harness::global().progress("walk");
    }
    Ok(())
}

#[test]
fn i09_rejects_shifted_collision_probe_and_loss_release() {
    let chair = TilePos {
        x: 32355,
        y: 32206,
        floor: -7,
    };
    let approach = TilePos { x: 32356, ..chair };
    assert!(require_actor_tile(approach, chair).is_err());
    assert!(require_actor_tile(chair, chair).is_ok());
    assert!(check_release_state((2, true, true), true).is_err());
    assert!(check_release_state((3, false, false), true).is_err());
    assert!(check_release_state((3, false, true), true).is_ok());
}

#[test]
fn i09_logout_gate_keeps_refusal_details() -> TestResult {
    let accepted = oteryn_dev_client::LogoutOutcome {
        command_id: 60,
        result_server_sequence: 187,
        status: CommandStatus::Accepted,
        result: Some(LogoutResult::Accepted),
    };
    assert!(require_clean_logout("initial", accepted).is_ok());
    for (result, detail) in [
        (Some(LogoutResult::Busy), "Busy"),
        (
            Some(LogoutResult::InFight {
                retry_after_ms: 500,
            }),
            "InFight",
        ),
        (None, "result: None"),
    ] {
        let refusal = oteryn_dev_client::LogoutOutcome {
            status: CommandStatus::Rejected,
            result,
            ..accepted
        };
        let Err(error) = require_clean_logout("initial", refusal) else {
            return Err("I09 logout gate accepted a refusal".into());
        };
        let error = error.to_string();
        assert!(error.contains(detail));
        assert!(error.contains("result_server_sequence: 187"));
    }
    Ok(())
}
