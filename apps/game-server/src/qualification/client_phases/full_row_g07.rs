//! G07: house furniture rotation and decorations (apps/client 0445-house-furniture-rotation).
//! 1. Admit the node-boot character; require the rotation capability (needs HOUSE and a native
//!    bundle map) in the negotiated session.
//! 2. QUERY page 0 of the rotatable furniture/decorations of the actor's current house: expect an
//!    accepted catalogue with at least one authoritative target.
//! 3. ROTATE the first target through the same request the panel sends: expect `Applied` with
//!    `Committed`.
//! 4. QUERY again: the rotated target must be listed with a newer revision (the state delta).
//! 5. Log out, freshly admit, QUERY: the durable revision equals the one seen after the rotate.
//!
//! The shared G01 fixture supplies settled ownership. Control assigns that House to the serving
//! node before the live journey walks to its authored entrance and requests the handoff.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{house_rotation as wire, house_wrap as wrap};
use sqlx::Connection;

const LANDING: [i32; 3] = [32360, 32253, 7];
const CHAIR_TILE: [i32; 3] = [32359, 32253, 7];
// Global Wooden Chair documents four facings; Crystal 201189f8 provides the item ID cycle.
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
            "step=command command_id={} status={:?} payload={:02x?}",
            response.command_id, response.status, response.payload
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

async fn logout(client: &mut DevClientSession) -> TestResult {
    let outcome = client.session_mut().logout().await?;
    if outcome.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={outcome:?}").into());
    }
    Ok(())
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
            "step=fixture-unpack command_id={} status={:?} payload={:02x?} decoded={:?}",
            reply.command_id,
            reply.status,
            reply.payload,
            wrap::Reply::decode(&reply.payload)
        )
        .into());
    }
    if chair_definition(clients, &key).await? != CHAIR_BEFORE {
        return Err("step=fixture-unpack observed=wrong-chair-or-tile".into());
    }
    evidence("G07_CHECK step=fixture-input kit=2777 chair=2360 tile=32359,32253,7");
    Ok(key)
}

async fn chair_definition(clients: &SeamClients<'_>, key: &[u8; 16]) -> TestResult<String> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT i.definition_production_key
         FROM game_item_instances i JOIN game_item_house_interior_locations h
             USING (item_instance_id,world_id)
         WHERE i.item_instance_id=encode($1,'hex')::uuid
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
    let revision = required("NODE_BOOT_MAP_REVISION")?;
    if revision.len() != 64 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("step=fixture-approach observed=invalid-world-map-digest".into());
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let result = sqlx::query(
        "INSERT INTO game_character_last_positions
            (character_id,world_id,tile_x,tile_y,tile_floor,coordinate_frame_digest,
             map_revision_digest,server_artifact_digest,character_lease_generation,write_sequence)
         SELECT encode($1,'hex')::uuid,world_id,$4,$5,$6,frame_binding_digest,
                decode($7,'hex'),server_artifact_digest,1,1
         FROM game_content_activations WHERE world_id=encode($2,'hex')::uuid
           AND channel_id=encode($3,'hex')::uuid ORDER BY activation_sequence DESC LIMIT 1",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(i32::from(approach.x))
    .bind(i32::from(approach.y))
    .bind(-i16::from(approach.floor))
    .bind(revision)
    .execute(&mut database)
    .await?;
    if result.rows_affected() != 1 {
        return Err("step=fixture-approach observed=missing-channel-content-activation".into());
    }
    Ok(approach)
}

async fn enter_house(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    use full_row_g01::HOUSE;
    use oteryn_dev_client::client_runtime::house_transfer as transfer;
    let world = full_e2ef7::qualification_world(clients)?;
    let entrance = authored_entrance()?;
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
        .gated_command(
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
    if reply.status != CommandStatus::Accepted
        || ack.house.as_deref() != Some(HOUSE)
        || ack.position != LANDING
    {
        return Err("step=house-entry observed=missing-authorized-house-scope".into());
    }
    evidence("G07_CHECK step=house-transfer status=PASS");
    Ok(())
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
    let mut client = full_row_g01::prepare_owned_house_live(clients, 0xc9).await?;
    let actual = tile(client.world_spatial().actor_position)?;
    if actual != approach {
        return Err(
            format!("step=fixture-approach expected={approach:?} observed={actual:?}").into(),
        );
    }
    evidence(&format!(
        "G07_CHECK step=fixture-approach position={approach:?}"
    ));
    assign_fixture_scope(clients).await?;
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
    character_prep::grant_item(&client, CHAIR_KIT, 1).await?;
    enter_house(&mut client, clients).await?;
    let key = prepare_chair(&mut client, clients).await?;
    let before = first_entry_with(&mut client, &key).await?;
    if chair_definition(clients, &key).await? != CHAIR_BEFORE {
        return Err("step=before-rotate observed=wrong-chair-orientation".into());
    }
    let target = wire::Target::Item {
        item: key,
        expected_revision: before,
    };
    let applied = exchange(&mut client, &wire::Request::Rotate(target)).await?;
    if applied != wire::Reply::Applied(wire::UseDisposition::Committed) {
        return Err(format!("step=rotate observed={applied:?};needed=committed").into());
    }
    let after = first_entry_with(&mut client, &key).await?;
    if before.checked_add(1) != Some(after) || chair_definition(clients, &key).await? != CHAIR_AFTER
    {
        return Err(format!(
            "step=rotate observed=revision:{before}->{after};needed=one-revision-and-chair-2361"
        )
        .into());
    }
    let session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xca, 0).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("step=fresh observed=reused-session".into());
    }
    enter_house(&mut fresh, clients).await?;
    let durable = first_entry_with(&mut fresh, &key).await?;
    if durable != after || chair_definition(clients, &key).await? != CHAIR_AFTER {
        return Err("step=fresh observed=chair-or-revision-not-durable".into());
    }
    logout(&mut fresh).await?;
    evidence("G07_CHECK step=rotation before=2360 after=2361 relog=2361 status=PASS");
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
