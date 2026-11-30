//! G07: house furniture rotation and decorations (apps/client 0445-house-furniture-rotation).
//! 1. Admit the node-boot character; require the rotation capability (needs HOUSE and a native
//!    bundle map) in the negotiated session.
//! 2. QUERY page 0 of the rotatable furniture/decorations of the actor's current house: expect an
//!    accepted catalogue with at least one authoritative target.
//! 3. ROTATE the exact chair through the same request the panel sends: expect `Applied` with
//!    `Committed`.
//! 4. QUERY again: the rotated target must be listed with a newer revision (the state delta).
//! 5. Log out, freshly admit, QUERY: the durable revision equals the one seen after the rotate.
//!
//! The shared G01 fixture supplies settled ownership. Control assigns that House to the serving
//! node before the live journey walks to its authored entrance and requests the handoff.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::SessionEvent;
use oteryn_protocol_oteryn::world_map::{MapDefinition, MapItem, MapOrigin, MapTile};
use oteryn_protocol_oteryn::{house_rotation as wire, house_wrap as wrap};
use sqlx::Connection;

const LANDING: [i32; 3] = [32360, 32253, 7];
const CHAIR_TILE: [i32; 3] = [32359, 32253, 7];
// https://tibia.fandom.com/wiki/Wooden_Chair lists four facings and IDs 2358–2361.
// Crystal 201189f871d23597b82caf88fd611454a2ddefb8, data/items/items.xml:4712–4718,
// independently specifies the transition from 2360 to 2361.
const CHAIR_BEFORE: &str = "oteryn:item.tibia.i2360";
const CHAIR_AFTER: &str = "oteryn:item.tibia.i2361";
const CHAIR_KIT: u32 = 2777;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(75), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "rotation-committed-and-durable".to_owned()),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G07.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

async fn exchange(
    client: &mut DevClientSession,
    request: &wire::Request,
) -> TestResult<wire::Reply> {
    let payload = request
        .encode()
        .ok_or("step=encode observed=request-refused")?;
    let response = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
            wire::COMMAND,
            &payload,
        )
        .await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!(
            "step=command command_id={} sequence={} status={:?} payload={:02x?}",
            response.command_id, response.server_sequence, response.status, response.payload
        )
        .into());
    }
    wire::Reply::decode(&response.payload)
        .ok_or_else(|| format!("step=decode observed=payload:{:?}", response.payload).into())
}

/// Stable identity of a target and its current revision.
fn identity(target: &wire::Target) -> (Vec<u8>, u64) {
    match target {
        wire::Target::Item {
            item,
            expected_revision,
        } => (item.to_vec(), *expected_revision),
        wire::Target::Base(base) => (base.placement.clone(), base.expected_revision),
    }
}

async fn prepare_chair(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<[u8; 16]> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let kits: Vec<(Vec<u8>, String, String)> = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), i.state_revision::text, h.acl_revision::text
         FROM game_item_instances i JOIN game_item_container_entries e
             USING (item_instance_id,world_id)
         JOIN game_house_properties h ON h.world_id=i.world_id AND h.house_key=$3
         WHERE i.world_id=encode($1,'hex')::uuid AND e.character_id=encode($2,'hex')::uuid
           AND i.definition_production_key=$4 AND i.quantity=1 AND i.lifecycle=1 LIMIT 2",
    )
    .bind(clients.world.as_slice())
    .bind(clients.characters[0].as_slice())
    .bind(full_row_g01::HOUSE)
    .bind(format!("oteryn:item.tibia.i{CHAIR_KIT}"))
    .fetch_all(&mut database)
    .await?;
    let [(kit, revision, acl_revision)] = kits.as_slice() else {
        return Err("step=fixture-input observed=expected-exactly-one-minted-chair-kit".into());
    };
    let key = kit.as_slice().try_into()?;
    let request = wrap::Request {
        action: wrap::Action::Unwrap,
        item: key,
        expected_revision: revision.parse()?,
        acl_revision: acl_revision.parse()?,
        position: CHAIR_TILE,
    };
    let reply = client
        .session_mut()
        .gated_command(
            wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
            wrap::COMMAND_WRAP,
            &request.encode(),
        )
        .await?;
    let committed = request
        .expected_revision
        .checked_add(1)
        .ok_or("chair kit revision overflow")?;
    if reply.status != CommandStatus::Accepted
        || wrap::Reply::decode(&reply.payload) != Some(wrap::Reply::Committed(committed))
    {
        return Err(format!(
            "step=fixture-unpack command_id={} sequence={} status={:?} payload={:02x?} decoded={:?}",
            reply.command_id,
            reply.server_sequence,
            reply.status,
            reply.payload,
            wrap::Reply::decode(&reply.payload)
        )
        .into());
    }
    if chair_state(clients, &key).await? != (CHAIR_BEFORE.to_owned(), committed) {
        return Err("step=fixture-unpack observed=wrong-chair-or-tile".into());
    }
    Ok(key)
}

async fn chair_state(clients: &SeamClients<'_>, key: &[u8; 16]) -> TestResult<(String, u64)> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (definition, revision): (String, String) = sqlx::query_as(
        "SELECT i.definition_production_key, i.state_revision::text
         FROM game_item_instances i JOIN game_item_house_interior_locations h
             USING (item_instance_id,world_id)
         JOIN game_house_ownership o ON o.world_id=h.world_id AND o.house_key=h.house_key
         WHERE i.item_instance_id=encode($1,'hex')::uuid
           AND o.owner_character_id=encode($5,'hex')::uuid
           AND i.world_id=encode($2,'hex')::uuid AND h.house_key=$3 AND h.spatial_position=$4
           AND i.quantity=1 AND i.lifecycle=1",
    )
    .bind(key.as_slice())
    .bind(clients.world.as_slice())
    .bind(full_row_g01::HOUSE)
    .bind(
        CHAIR_TILE
            .into_iter()
            .flat_map(i32::to_be_bytes)
            .collect::<Vec<_>>(),
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    Ok((definition, revision.parse()?))
}

/// Read the complete durable carried tree and house contents other than the asserted chair.
async fn collateral_items(
    clients: &SeamClients<'_>,
    chair: &[u8; 16],
) -> TestResult<Vec<serde_json::Value>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE roots AS (
             SELECT e.item_instance_id, e.world_id, to_jsonb(e) AS location
             FROM game_character_equipment_slots e WHERE e.character_id=encode($1,'hex')::uuid
             UNION
             SELECT e.item_instance_id, e.world_id, to_jsonb(e)
             FROM game_item_container_slots e WHERE e.character_id=encode($1,'hex')::uuid
             UNION
             SELECT e.item_instance_id, e.world_id, to_jsonb(e)
             FROM game_item_container_entries e WHERE e.character_id=encode($1,'hex')::uuid
             UNION
             SELECT e.item_instance_id, e.world_id, to_jsonb(e)
             FROM game_item_house_interior_locations e
             WHERE e.world_id=encode($2,'hex')::uuid AND e.house_key=$3
               AND e.item_instance_id<>encode($4,'hex')::uuid
         ), items AS (
             SELECT * FROM roots
             UNION
             SELECT n.item_instance_id, n.world_id, to_jsonb(n)
             FROM game_item_nested_entries n
             JOIN items p ON n.parent_item_instance_id=p.item_instance_id AND n.world_id=p.world_id
         )
         SELECT jsonb_build_object('instance', to_jsonb(i), 'location', e.location)
         FROM items e JOIN game_item_instances i USING (item_instance_id,world_id)
         ORDER BY e.item_instance_id",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(full_row_g01::HOUSE)
    .bind(chair.as_slice())
    .fetch_all(&mut database)
    .await?)
}

async fn chair_custody(
    clients: &SeamClients<'_>,
    key: &[u8; 16],
) -> TestResult<(String, String, serde_json::Value)> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT i.definition_revision_ref, h.stack_ordinal::text, to_jsonb(p)
         FROM game_item_instances i
         JOIN game_item_house_interior_locations h USING (world_id,item_instance_id)
         JOIN game_item_house_reclaim_provenance p USING (world_id,item_instance_id,house_key)
         WHERE i.world_id=encode($1,'hex')::uuid AND i.item_instance_id=encode($2,'hex')::uuid
           AND p.reclaim_subject_character_id=encode($3,'hex')::uuid",
    )
    .bind(clients.world.as_slice())
    .bind(key.as_slice())
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?)
}

async fn assign_fixture_scope(clients: &SeamClients<'_>) -> TestResult {
    use crate::durability::house_scope_handoff::{
        HouseId, HouseScopeAssignmentCommand, HouseScopeAssignmentOutcome,
        HouseScopeAssignmentRequest,
    };
    use crate::durability::runtime_scope_assignment::{
        ControlActor, NodeRegistrationFact, OperationKey,
    };
    use full_row_g01::HOUSE;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (node, revision, role): (Vec<u8>, String, String) = sqlx::query_as(
        "SELECT uuid_send(holder_node_id),holder_registration_revision::text,session_user::text
         FROM game_runtime_scope_assignments WHERE world_id=encode($1,'hex')::uuid
           AND channel_id=encode($2,'hex')::uuid AND state=1",
    )
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .fetch_one(&mut database)
    .await?;
    let house =
        HouseId::new(WorldId::decode(&clients.world)?, HOUSE).ok_or("G07 House identity")?;
    let grant = sqlx::query(
        "INSERT INTO game_control_house_scope_grants(control_role,world_id,house_key,operation)
         VALUES(session_user,encode($1,'hex')::uuid,$2,1) ON CONFLICT DO NOTHING",
    )
    .bind(clients.world.as_slice())
    .bind(HOUSE)
    .execute(&mut database)
    .await?;
    if grant.rows_affected() != 1 {
        return Err("G07 scope grant already existed".into());
    }
    evidence("FIXTURE row=G07 house_scope_grant=inserted");
    let target =
        NodeRegistrationFact::new(crate::foundation::NodeId::decode(&node)?, revision.parse()?);
    let root = crate::durability::DurabilityRoot::connect_test_runtime(clients.url)?;
    root.maintain_ready_once().await?;
    let request = HouseScopeAssignmentRequest {
        operation_key: OperationKey::from_bytes([0xc9; 32]),
        actor: ControlActor::new(&role).map_err(|error| format!("G07 Control actor: {error:?}"))?,
        actor_role: role,
        command: HouseScopeAssignmentCommand::Assign { house, target },
    };
    let outcome = root
        .assign_house_scope(request)
        .await
        .map_err(|error| format!("G07 scope assignment: {error:?}"))?;
    if !matches!(outcome, HouseScopeAssignmentOutcome::Committed(_)) {
        return Err(format!("G07 scope assignment refused: {outcome:?}").into());
    }
    Ok(())
}

fn authored_entrance() -> TestResult<TilePos> {
    use full_row_g01::HOUSE;
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/houses/houses-00500-00994.json"
    ))?;
    let house = catalogue["houses"]
        .as_array()
        .and_then(|houses| {
            houses
                .iter()
                .find(|house| house["identity"]["key"] == HOUSE)
        })
        .ok_or("G07 authored house missing")?;
    let coordinate = |name| {
        house["entrance"][name]
            .as_u64()
            .ok_or("G07 authored entrance coordinate")
    };
    Ok(TilePos {
        x: u16::try_from(coordinate("x")?)?,
        y: u16::try_from(coordinate("y")?)?,
        floor: -i8::try_from(coordinate("z")?)?,
    })
}

async fn seed_approach(clients: &SeamClients<'_>) -> TestResult<TilePos> {
    let entrance = authored_entrance()?;
    let approach = TilePos {
        y: entrance
            .y
            .checked_sub(1)
            .ok_or("G07 entrance has no north tile")?,
        ..entrance
    };
    let world = full_e2ef7::qualification_world(clients)?;
    let frame = world.frame_binding_digest(WorldId::decode(&clients.world)?);
    let revision = world.map_revision_digest();
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let result = sqlx::query(
        "INSERT INTO game_character_last_positions
            (character_id,world_id,tile_x,tile_y,tile_floor,coordinate_frame_digest,
             map_revision_digest,server_artifact_digest,character_lease_generation,write_sequence)
         SELECT encode($1,'hex')::uuid,world_id,$4,$5,$6,$7,$8,server_artifact_digest,1,1
         FROM game_content_activations WHERE world_id=encode($2,'hex')::uuid
           AND channel_id=encode($3,'hex')::uuid ORDER BY activation_sequence DESC LIMIT 1",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(i32::from(approach.x))
    .bind(i32::from(approach.y))
    .bind(-i16::from(approach.floor))
    .bind(frame.as_slice())
    .bind(revision.as_slice())
    .execute(&mut database)
    .await?;
    if result.rows_affected() != 1 {
        return Err("step=fixture-approach observed=missing-channel-content-activation".into());
    }
    Ok(approach)
}

async fn enter_house(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<Vec<Vec<u8>>> {
    use full_row_g01::HOUSE;
    use oteryn_dev_client::client_runtime::house_transfer as transfer;
    let world = full_e2ef7::qualification_world(clients)?;
    let entrance = authored_entrance()?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at == entrance
    })
    .ok_or("step=house-entry observed=no-route-to-authored-entrance")?;
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("G07 route landing")?;
        harness_support::route_step_expected(client, direction, expected).await?;
    }
    let request = transfer::encode_house_transfer_intent(&transfer::HouseTransferIntent {
        exit: false,
        house: HOUSE.into(),
    })
    .map_err(|error| format!("G07 house entry encoding: {error:?}"))?;
    client.session_mut().start_qualification_capture();
    let reply = client
        .session_mut()
        .gated_command(
            transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            transfer::COMMAND_TYPE_HOUSE_TRANSFER,
            &request,
        )
        .await?;
    let ack = transfer::decode_house_transfer_ack(&reply.payload).map_err(|error| {
        format!(
            "step=house-entry command_id={} sequence={} status={:?} decode={error:?}",
            reply.command_id, reply.server_sequence, reply.status
        )
    })?;
    if reply.status != CommandStatus::Accepted
        || ack.house.as_deref() != Some(HOUSE)
        || ack.position != LANDING
    {
        return Err("step=house-entry observed=missing-authorized-house-scope".into());
    }
    evidence("G07_CHECK step=house-transfer status=PASS");
    client
        .session_mut()
        .take_qualification_capture()
        .ok_or_else(|| "missing live transfer capture".into())
}

fn chair_tile() -> oteryn_protocol_oteryn::world_spatial::ActorPosition {
    oteryn_protocol_oteryn::world_spatial::ActorPosition {
        x: CHAIR_TILE[0],
        y: CHAIR_TILE[1],
        floor: 7,
    }
}

fn chair_map_item(tile: &MapTile, expected: MapDefinition, appearance: u16) -> TestResult<MapItem> {
    if tile.position != chair_tile() || tile.more {
        return Err("G07 chair tile missing or truncated".into());
    }
    let mut items = tile.items.iter().filter(|item| item.definition == expected);
    let item = items
        .next()
        .ok_or("G07 expected chair definition missing from house map")?;
    if items.next().is_some()
        || item.count != 1
        || item.appearance_id != appearance
        || !matches!(item.origin, MapOrigin::Handle(_))
    {
        return Err(format!("G07 incorrect or duplicate visible chair: {item:?}").into());
    }
    Ok(*item)
}

fn assert_rotated_tile(expected: &MapTile, tiles: &[MapTile]) -> TestResult {
    if tiles != std::slice::from_ref(expected) {
        return Err(format!(
            "G07 first rotation map delta expected={expected:?} observed={tiles:?}"
        )
        .into());
    }
    Ok(())
}

async fn read_chair_map_update(
    client: &mut DevClientSession,
    mut inspect: impl FnMut(SessionEvent) -> TestResult,
) -> TestResult<oteryn_session::AppliedDelta<oteryn_protocol_oteryn::world_map::WorldMapViewDelta>>
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let mut observed = None;
    loop {
        for event in client.take_events() {
            match event {
                SessionEvent::WorldMap(delta) if observed.is_none() => observed = Some(delta),
                event => inspect(event)?,
            }
        }
        if let Some(delta) = observed {
            return Ok(delta);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("G07 missing immediate post-command house map delta".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "G07",
        "level 20, ended authored auction and approach tile",
        "house ownership prerequisite",
    );
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_G07_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let approach = seed_approach(clients).await?;
    evidence(&format!("FIXTURE_PLACEMENT row=G07 position={approach:?}"));
    let mut client = full_row_g01::prepare_owned_house_live(clients, 0xc9).await?;
    let actual = tile(client.world_spatial().actor_position)?;
    if actual != approach {
        return Err(
            format!("step=fixture-approach expected={approach:?} observed={actual:?}").into(),
        );
    }
    assign_fixture_scope(clients).await?;
    evidence("FIXTURE row=G07 house_scope_assignment=committed");
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1)
    {
        let selected = format!("{:?}", client.selected_capabilities());
        harness_support::asserted_logout(&mut client, clients.url).await?;
        return Err(format!(
            "step=admit observed=capability-445-not-selected;selected={selected};needed=house-capability"
        )
        .into());
    }
    character_prep::grant_item(&client, CHAIR_KIT, 1).await?;
    evidence("FIXTURE row=G07 kit=2777 quantity=1");
    let admission_frames = enter_house(&mut client, clients).await?;
    let mut setup_events = client.take_events();
    let key = prepare_chair(&mut client, clients).await?;
    let index = provisioning::item_index()?;
    let before_def = MapDefinition::Item(provisioning::item_reference(&index, 2360)?);
    let after_ref = provisioning::item_reference(&index, 2361)?;
    let after_def = MapDefinition::Item(after_ref);
    let unwrap = read_chair_map_update(&mut client, |event| match event {
        SessionEvent::Inventory(_)
        | SessionEvent::InventoryCapacity(_)
        | SessionEvent::ContainerViews(_) => {
            setup_events.push(event);
            Ok(())
        }
        _ => Err(format!("G07 unexpected unwrap publication: {event:?}").into()),
    })
    .await?;
    let before_tile = unwrap
        .value
        .tiles
        .iter()
        .find(|tile| tile.position == chair_tile())
        .ok_or("G07 unwrap did not publish chair tile")?;
    let item = chair_map_item(before_tile, before_def, 2360)?;
    let MapOrigin::Handle(chair_handle) = item.origin else {
        return Err("G07 chair has no map handle".into());
    };
    let mut expected_tile = before_tile.clone();
    for entry in &mut expected_tile.items {
        if *entry == item {
            entry.definition = after_def;
            entry.appearance_id = 2361;
        }
    }
    let session = client.join_snapshot().game_session_id;
    let commands = client.session_mut().next_command_id();
    let sequence = client.session_mut().last_server_sequence();
    client.session_mut().start_qualification_capture();
    let before_catalogue = catalogue(&mut client).await?;
    let before = exact_chair(&before_catalogue, &key)?;
    if chair_state(clients, &key).await? != (CHAIR_BEFORE.to_owned(), before) {
        return Err("step=before-rotate observed=wrong-chair-orientation".into());
    }
    let custody = chair_custody(clients, &key).await?;
    if custody.0 != "definition-r1" {
        return Err("G07 unexpected chair definition reference revision".into());
    }
    let collateral = collateral_items(clients, &key).await?;
    // The setup inventory changes belong to the fixture, before the rotation under test.
    setup_events.extend(client.take_events());
    let capacity = harness_support::RotationCollateral::from_setup(setup_events);
    let inventory = client.inventory().cloned();
    let container_domain = oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;
    let containers = client
        .session_mut()
        .gated_snapshot(container_domain)
        .map(|value| value.payload.clone());
    let target = wire::Target::Item {
        item: key,
        expected_revision: before,
    };
    let applied = exchange(&mut client, &wire::Request::Rotate(target)).await?;
    if applied != wire::Reply::Applied(wire::UseDisposition::Committed) {
        return Err(format!("step=rotate observed={applied:?};needed=committed").into());
    }
    let result_sequence = client.last_server_sequence();
    let publication =
        read_chair_map_update(&mut client, |event| capacity.check_collateral(vec![event])).await?;
    if result_sequence.checked_add(1) != Some(publication.server_sequence)
        || !publication.value.cleared.is_empty()
    {
        return Err("G07 rotation map delta was delayed or cleared other tiles".into());
    }
    assert_rotated_tile(&expected_tile, &publication.value.tiles)?;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("G07 client house map missing")?;
    let visible = map
        .tiles
        .iter()
        .find(|tile| tile.position == chair_tile())
        .ok_or("G07 chair tile missing from applied map")?;
    assert_rotated_tile(&expected_tile, std::slice::from_ref(visible))?;
    // The commit reply is the barrier for durable state. A later query must not repair it.
    let expected_revision = before
        .checked_add(1)
        .ok_or("chair rotation revision overflow")?;
    if chair_state(clients, &key).await? != (CHAIR_AFTER.to_owned(), expected_revision)
        || chair_custody(clients, &key).await? != custody
        || collateral_items(clients, &key).await? != collateral
    {
        return Err("step=rotate observed=unexpected-state-at-commit".into());
    }
    capacity.check_collateral(client.take_events())?;
    let after_catalogue = catalogue(&mut client).await?;
    let after = exact_chair(&after_catalogue, &key)?;
    let mut expected_catalogue = before_catalogue;
    for entry in &mut expected_catalogue.entries {
        if identity(&entry.target).0 == key {
            entry.target = wire::Target::Item {
                item: key,
                expected_revision: after,
            };
        }
    }
    if client.inventory() != inventory.as_ref()
        || client
            .session_mut()
            .gated_snapshot(container_domain)
            .map(|value| value.payload.as_slice())
            != containers.as_deref()
    {
        return Err("step=rotate observed=collateral-inventory-change".into());
    }
    capacity.check_collateral(client.take_events())?;
    if collateral_items(clients, &key).await? != collateral {
        return Err("step=rotate observed=durable-collateral-item-change".into());
    }
    if expected_catalogue != after_catalogue {
        return Err("step=rotate observed=collateral-catalogue-change".into());
    }
    let frames = client
        .session_mut()
        .take_qualification_capture()
        .ok_or("G07 capture missing")?;
    if after != expected_revision {
        return Err(format!(
            "step=rotate observed=revision:{before}->{after};needed=one-revision-and-chair-2361"
        )
        .into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    capacity.check_collateral(client.take_events())?;
    if collateral_items(clients, &key).await? != collateral {
        return Err("step=logout observed=durable-collateral-item-change".into());
    }
    drop(client);
    let mut fresh = connect_character(clients, 0xca, 0).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("step=fresh observed=reused-session".into());
    }
    if fresh
        .session_mut()
        .gated_snapshot(oteryn_protocol_oteryn::house_transfer::STATE_DOMAIN_HOUSE_SCOPE)
        .is_none()
    {
        enter_house(&mut fresh, clients).await?;
    }
    let fresh_map = fresh
        .session_mut()
        .world_map_snapshot()
        .ok_or("G07 relog house map missing")?;
    let fresh_tile = fresh_map
        .tiles
        .iter()
        .find(|tile| tile.position == chair_tile())
        .ok_or("G07 relog chair tile missing")?;
    chair_map_item(fresh_tile, after_def, 2361)?;

    let durable_catalogue = catalogue(&mut fresh).await?;
    let durable = exact_chair(&durable_catalogue, &key)?;
    if collateral_items(clients, &key).await? != collateral
        || chair_custody(clients, &key).await? != custody
        || durable_catalogue != after_catalogue
        || durable != after
        || chair_state(clients, &key).await? != (CHAIR_AFTER.to_owned(), after)
    {
        return Err("step=fresh observed=chair-or-revision-not-durable".into());
    }
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    let capture = serde_json::json!({
        "run": required("G07_RUN_ID")?,
        "session": session.as_bytes(),
        "first_command": commands,
        "first_sequence": sequence,
        "admission_frames": admission_frames,
        "chair_handle": chair_handle.get(),
        "map_content": unwrap.value.header.content_generation,
        "map_bundle": unwrap.value.header.bundle_digest,
        "map_epoch": unwrap.value.header.reset_epoch,
        "map_origin": [unwrap.value.header.origin.x, unwrap.value.header.origin.y, i32::from(unwrap.value.header.origin.floor)],
        "map_first_floor": unwrap.value.header.first_visible_floor,
        "before_map_revision": unwrap.new_revision,
        "after_ref": after_ref.get(),
        "frames": frames,
    });
    let path = required("G07_CAPTURE")?;
    let output = std::fs::File::create_new(&path)?;
    serde_json::to_writer(output, &capture)?;
    evidence(&format!("G07_CAPTURE path={path}"));
    evidence("G07_CHECK step=rotation before=2360 after=2361 relog=2361 status=PASS");
    Ok(())
}

async fn catalogue(client: &mut DevClientSession) -> TestResult<wire::Catalogue> {
    match exchange(client, &wire::Request::Query(0)).await? {
        wire::Reply::Catalogue(catalogue) if catalogue.page == 0 => Ok(catalogue),
        reply => Err(format!("step=query observed={reply:?}").into()),
    }
}

fn exact_chair(catalogue: &wire::Catalogue, key: &[u8; 16]) -> TestResult<u64> {
    let mut matches = catalogue
        .entries
        .iter()
        .filter_map(|entry| match entry.target {
            wire::Target::Item {
                item,
                expected_revision,
            } if &item == key => Some(expected_revision),
            _ => None,
        });
    let revision = matches
        .next()
        .ok_or("step=query observed=rotated-target-not-listed")?;
    if matches.next().is_some() {
        return Err("step=query observed=duplicate-chair".into());
    }
    Ok(revision)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_stale_missing_and_duplicate_house_publications() -> TestResult {
        let mut expected = MapTile {
            position: chair_tile(),
            items: Vec::new(),
            more: false,
            ground_speed: 100,
        };
        expected.items.push(MapItem {
            definition: MapDefinition::Item(2361u32.try_into()?),
            count: 1,
            sub_type: 0,
            origin: MapOrigin::Handle(1u64.try_into()?),
            appearance_id: 2361,
        });
        assert_rotated_tile(&expected, std::slice::from_ref(&expected))?;
        let mut stale = expected.clone();
        stale.items[0].appearance_id = 2360;
        assert!(assert_rotated_tile(&expected, &[stale]).is_err());
        assert!(assert_rotated_tile(&expected, &[]).is_err());
        let mut duplicate = expected.clone();
        duplicate.items.push(expected.items[0]);
        assert!(assert_rotated_tile(&expected, &[duplicate]).is_err());
        Ok(())
    }

    #[test]
    fn identity_separates_item_and_base_targets() {
        let item = wire::Target::Item {
            item: [7; 16],
            expected_revision: 9,
        };
        assert_eq!(identity(&item), (vec![7; 16], 9));
        assert_eq!(token("a  b"), "a-b");
    }
}
