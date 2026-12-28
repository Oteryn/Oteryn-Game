//! G07: house furniture rotation and decorations (apps/client 0445-house-furniture-rotation).
//! 1. Admit the node-boot character; require the rotation capability (needs HOUSE and a native
//!    bundle map) in the negotiated session.
//! 2. QUERY page 0 of the rotatable furniture/decorations of the actor's current house: expect an
//!    accepted catalogue with at least one authoritative target.
//! 3. ROTATE an authored, visible target with a distinct destination through the same request the panel sends: expect `Applied` with
//!    `Committed`.
//! 4. QUERY again: the rotated target must be listed with a newer revision and the content-defined appearance on the map.
//! 5. Log out, freshly admit, QUERY: the durable revision and appearance must match the committed rotation.
//!
//! The shared G01 fixture supplies settled ownership. Control assigns that House to the serving
//! node before the live journey walks to its authored entrance and requests the handoff.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::house_rotation as wire;
use sqlx::Connection;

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
    let response = character_prep::command_unless_busy(
        client, wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1, wire::COMMAND, &payload,
    ).await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!("step=command observed=status:{:?}", response.status).into());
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

use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin, WorldMapViewSnapshot};

fn placement_item(
    map: &WorldMapViewSnapshot,
    placement: &[u8],
) -> Option<MapDefinition> {
    for cell in &map.tiles {
        let at = tile(cell.position).ok()?;
        for item in &cell.items {
            let MapOrigin::BaseOrdinal { ordinal, .. } = item.origin else { continue };
            let key = crate::map::view::placement_key(at, ordinal)?;
            if placement.get(..32) == Some(map.header.bundle_digest.as_slice())
                && placement.get(32..) == Some(key.to_be_bytes().as_slice())
            {
                return Some(item.definition);
            }
        }
    }
    None
}

#[derive(serde::Deserialize)]
struct Rotation {
    item_id: u32,
    target: u32,
    kind: String,
}

/// Walk beside the nearest visible rotatable house item: the catalogue lists only adjacent ones.
async fn approach_rotatable(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    rotation: impl Fn(u32) -> Option<u32>,
) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let house = full_row_g01::authored_house()?;
    let tiles: Vec<(u16, u16, u8)> = serde_json::from_value(house["tiles"].clone())?;
    let mut own = std::collections::BTreeSet::new();
    for (x, y, z) in tiles {
        own.insert(TilePos {
            x,
            y,
            floor: -i8::try_from(z)?,
        });
    }
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("missing house map")?;
    let index = provisioning::item_index()?;
    let mut items = Vec::new();
    let mut seen = Vec::new();
    for cell in &map.tiles {
        let at = tile(cell.position)?;
        if !own.contains(&at) {
            continue;
        }
        for item in &cell.items {
            let MapDefinition::Item(reference) = item.definition else {
                continue;
            };
            let Some(source) = index
                .definition_at(reference)
                .and_then(|(key, _)| key.strip_prefix("oteryn:item.tibia.i"))
                .and_then(|id| id.parse::<u32>().ok())
            else {
                continue;
            };
            seen.push(source);
            if rotation(source).is_some_and(|target| target != source) {
                items.push(at);
            }
        }
    }
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| {
        own.contains(&at)
            && items.iter().any(|item| {
                item.floor == at.floor && item.x.abs_diff(at.x).max(item.y.abs_diff(at.y)) == 1
            })
    })
    .ok_or_else(|| format!("no way beside rotatable house furniture: from={from:?} rotatable={items:?} house_items={seen:?}"))?;
    walk(client, world, &path).await
}

async fn rotation_plan(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<(wire::Target, MapDefinition)> {
    let index = provisioning::item_index()?;
    let fixed: std::collections::BTreeMap<String, [u32; 2]> = serde_json::from_str(include_str!(
        "../../../../../content/houses/static-rotations.json"
    ))?;
    let actions: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/content-schema/native-gameplay/house-decoration-actions.json"
    ))?;
    let rules: Vec<Rotation> = serde_json::from_value(actions["native_transforms"].clone())?;
    let rotation = |source: u32| {
        fixed.values().find(|pair| pair[0] == source).map(|pair| pair[1])
            .or_else(|| rules.iter().find(|r| r.kind == "ROTATE" && r.item_id == source).map(|r| r.target))
    };
    approach_rotatable(client, clients, rotation).await?;
    let wire::Reply::Catalogue(catalogue) = exchange(client, &wire::Request::Query(0)).await? else {
        return Err("rotation catalogue refused".into());
    };
    let map = client.session_mut().world_map_snapshot().ok_or("missing house map")?;
    let offered = catalogue.entries.len();
    let mut seen = Vec::new();
    for entry in catalogue.entries {
        let wire::Target::Base(base) = &entry.target else { continue };
        let Some(MapDefinition::Item(reference)) = placement_item(&map, &base.placement) else {
            continue;
        };
        let Some(source) = index.definition_at(reference)
            .and_then(|(key, _)| key.strip_prefix("oteryn:item.tibia.i"))
            .and_then(|id| id.parse::<u32>().ok()) else { continue };
        seen.push(source);
        if let Some(destination) = rotation(source).filter(|id| *id != source) {
            return Ok((entry.target, MapDefinition::Item(provisioning::item_reference(&index, destination)?)));
        }
    }
    let here = client.world_spatial().actor_position;
    Err(format!("missing visible authored furniture with a distinct rotation target: at={here:?} catalogue_entries={offered} visible_items={seen:?} map_tiles={}", map.tiles.len()).into())
}

async fn require_orientation(
    client: &mut DevClientSession,
    key: &[u8],
    expected: MapDefinition,
) -> TestResult {
    character_prep::await_state(client, "rotated house map item", |client, _| {
        let map = client.session_mut().world_map_snapshot()?;
        (placement_item(&map, key) == Some(expected)).then_some(())
    }).await
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let (result, detail, _, _) = fixture_logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={detail}").into());
    }
    Ok(())
}

/// The relog before the durability read observes the first logout result.
async fn durable_logout(client: &mut DevClientSession) -> TestResult {
    let (result, detail, _, _) = logout_once(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={detail}").into());
    }
    Ok(())
}

pub(super) async fn assign_fixture_scope(clients: &SeamClients<'_>) -> TestResult {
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
    sqlx::query(
        "INSERT INTO game_control_house_scope_grants(control_role,world_id,house_key,operation)
         VALUES(session_user,encode($1,'hex')::uuid,$2,1) ON CONFLICT DO NOTHING",
    )
    .bind(clients.world.as_slice())
    .bind(HOUSE)
    .execute(&mut database)
    .await?;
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
    if !matches!(
        outcome,
        HouseScopeAssignmentOutcome::Committed(_) | HouseScopeAssignmentOutcome::Replayed
    ) {
        return Err(format!("G07 scope assignment refused: {outcome:?}").into());
    }
    Ok(())
}

async fn enter_house(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    use full_row_g01::HOUSE;
    use oteryn_dev_client::client_runtime::house_transfer as transfer;
    let world = full_e2ef7::qualification_world(clients)?;
    let house = full_row_g01::authored_house()?;
    let coordinate = |name| {
        house["entrance"][name]
            .as_u64()
            .ok_or("G07 authored entrance coordinate")
    };
    let entrance = TilePos {
        x: u16::try_from(coordinate("x")?)?,
        y: u16::try_from(coordinate("y")?)?,
        floor: -i8::try_from(coordinate("z")?)?,
    };
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at == entrance
    })
    .ok_or("step=house-entry observed=no-route-to-authored-entrance")?;
    walk(client, world, &path).await?;
    let request = transfer::encode_house_transfer_intent(&transfer::HouseTransferIntent {
        exit: false,
        house: HOUSE.into(),
    })
    .map_err(|error| format!("G07 house entry encoding: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            transfer::COMMAND_TYPE_HOUSE_TRANSFER,
            &request,
        )
        .await?;
    let ack = transfer::decode_house_transfer_ack(&reply.payload).map_err(|error| {
        format!(
            "step=house-entry status={:?} decode={error:?}",
            reply.status
        )
    })?;
    if reply.status != CommandStatus::Accepted || ack.house.as_deref() != Some(HOUSE) {
        return Err("step=house-entry observed=missing-authorized-house-scope".into());
    }
    evidence("G07_CHECK step=house-transfer status=PASS");
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let accounts = [required("NODE_BOOT_G01_ACCOUNT")?];
    let characters = [full_row_g01::fixture_character(clients, &accounts[0]).await?];
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded("G07.full", "settled G01 house", "access the authored furniture through its owner");
    full_row_g01::prepare_owned_house(clients).await?;
    assign_fixture_scope(clients).await?;
    let mut client = connect_character(clients, 0xc9, 0).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1)
    {
        let selected = format!("{:?}", client.selected_capabilities());
        logout(&mut client).await?;
        return Err(format!(
            "step=admit observed=capability-445-not-selected;selected={selected};needed=house-capability"
        )
        .into());
    }
    enter_house(&mut client, clients).await?;
    let (target, expected) = match rotation_plan(&mut client, clients).await {
        Ok(plan) => plan,
        Err(error) => {
            logout(&mut client).await?;
            return Err(format!("step=query observed={error}").into());
        }
    };
    let (key, before) = identity(&target);
    let applied = exchange(&mut client, &wire::Request::Rotate(target)).await?;
    if applied != wire::Reply::Applied(wire::UseDisposition::Committed) {
        return Err(format!("step=rotate observed={applied:?};needed=committed").into());
    }
    let after = first_entry_with(&mut client, &key).await?;
    let expected_revision = before.checked_add(1).ok_or("rotation revision overflow")?;
    if after != expected_revision {
        return Err(format!("step=rotate observed=revision:{before}->{after};needed={expected_revision}").into());
    }
    require_orientation(&mut client, &key, expected).await?;
    durable_logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xca, 0).await?;
    // Fresh admission may restore the saved House scope. Enter from the
    // authored door only when the join snapshot is in the Channel.
    if fresh
        .session_mut()
        .gated_snapshot(oteryn_protocol_oteryn::house_transfer::STATE_DOMAIN_HOUSE_SCOPE)
        .is_none()
    {
        enter_house(&mut fresh, clients).await?;
    }
    let durable = first_entry_with(&mut fresh, &key).await;
    let orientation = require_orientation(&mut fresh, &key, expected).await;
    logout(&mut fresh).await?;
    orientation?;
    if durable? != expected_revision {
        return Err("step=fresh observed=revision-not-durable".into());
    }
    Ok(())
}

/// Revision of the target with identity `key` in the current page-0 catalogue.
async fn first_entry_with(client: &mut DevClientSession, key: &[u8]) -> TestResult<u64> {
    match exchange(client, &wire::Request::Query(0)).await? {
        wire::Reply::Catalogue(catalogue) => catalogue
            .entries
            .iter()
            .map(|entry| identity(&entry.target))
            .find(|(candidate, _)| candidate == key)
            .map(|(_, revision)| revision)
            .ok_or_else(|| "step=query observed=rotated-target-not-listed".into()),
        wire::Reply::Applied(disposition) => {
            Err(format!("step=query observed=applied:{disposition:?}").into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
