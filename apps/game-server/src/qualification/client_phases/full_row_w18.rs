//! W18: podium/show-off sockets and house interactive cosmetics.
//!
//! Concrete player scenario, derived from W18 in the audit and scenario matrix and from
//! `gameplay_transport/house_podium.rs` plus its durable owner:
//! 1. Admit the node-boot character and send HOUSE QUERY for the character's real world and
//!    Thais.  Assert an accepted, decodable page.  If an open auction is returned, send HOUSE
//!    BID for that server-returned house and assert the result; if there is neither an owned
//!    house nor an auction, fail here with the observed page (the server needs an ordinary
//!    player-reachable auction or harness-provisioned ownership).
//! 2. Enter the owned house with HOUSE TRANSFER and assert the accepted scope transition.
//! 3. Acquire a podium through an ordinary buy/loot/pick-up/furnishing action, then obtain its
//!    item-instance UUID from a server reply.  Send PODIUM QUERY with that UUID and assert the
//!    initial projection.  Never synthesize an item UUID; if no legitimate route exposes one,
//!    fail at this step and name the missing acquisition/identity reply.
//! 4. Send PODIUM SET using the queried revision and a content key valid for the real podium
//!    kind.  Assert Accepted with revision + 1, then send PODIUM PROJECTION and assert kind,
//!    display, direction, key, and revision.
//! 5. Send the same stale PODIUM SET and assert the Changed refusal and an unchanged projection.
//! 6. Log out, freshly admit the same character, re-enter the house, query/projection using the
//!    previously server-issued UUID, and assert the durable display is identical.
//!
//! Steps after a blocked prerequisite are deliberately not fabricated.  The single row result
//! reports the first real player command/reply that prevents the complete lifecycle.

use super::*;
use oteryn_dev_client::{DevClientSession, client_runtime::{house, raw_feature}};
use oteryn_protocol_oteryn::house as house_wire;
use sqlx::Connection;

const TOWN_KEY: &str = "oteryn:content.area.city.thais";
const OWNED_HOUSE: &str = "oteryn:content.house.alai_flats_flat_03";
// The remaining rows in this shard exercise the second packet character.
const FIXTURE_CHARACTER: usize = 0;
const PODIUM_KEY: &str = "oteryn:item.tibia.i42367";
const PODIUM_NAME: &str = "podium of tenacity";
const DISPLAY_KEY: &str = "oteryn:creature.rat";

fn auction_is_open(ends_ms: Option<u64>, now_ms: u64) -> bool {
    ends_ms.is_some_and(|deadline| deadline > now_ms)
}

/// Populate the disposable World through the control database, as G01 does for
/// settled ownership. An authored House is only metadata until a property exists.
async fn prepare_open_auctions(clients: &SeamClients<'_>) -> TestResult<Vec<String>> {
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/houses/houses-00000-00499.json"
    ))?;
    let mut houses: Vec<_> = catalogue["houses"].as_array()
        .ok_or("W18 authored House catalogue")?
        .iter()
        .filter(|house| house["town"]["key"] == TOWN_KEY && house["kind"] == "private_house")
        .filter_map(|house| Some((
            house["identity"]["key"].as_str()?,
            house["rent_gold"].as_i64().filter(|rent| *rent > 0)?,
        )))
        .collect();
    houses.sort_unstable_by_key(|(key, _)| *key);
    let [(first, first_rent), (second, second_rent), ..] = houses.as_slice() else {
        return Err("W18 needs two authored Thais houses with rent".into());
    };
    let keys = vec![(*first).to_owned(), (*second).to_owned()];
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    open_fixture_auctions(
        &mut database,
        &clients.world,
        &clients.channel,
        &keys,
        &[*first_rent, *second_rent],
    )
    .await?;
    Ok(keys)
}

async fn open_fixture_auctions(
    database: &mut sqlx::PgConnection,
    world: &[u8; 16],
    channel: &[u8; 16],
    keys: &[String],
    rents: &[i64],
) -> TestResult {
    let mut tx = database.begin().await?;
    // One hour is the existing PG fixture's observation window. The fixture is
    // initialized after activation so the query sees the exact live digest.
    sqlx::query(
        "WITH activation AS (
             SELECT world_id,server_artifact_digest FROM game_content_activations
              WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
              ORDER BY activation_sequence DESC LIMIT 1
         ), properties AS (
             INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest)
             SELECT a.world_id,h.key,'private_house',2,h.rent,a.server_artifact_digest
             FROM activation a CROSS JOIN unnest($3::text[],$4::bigint[]) AS h(key,rent)
             ON CONFLICT(world_id,house_key) DO UPDATE
               SET state=2, revision=game_house_properties.revision+1
               WHERE game_house_properties.state=1
                 AND game_house_properties.kind=EXCLUDED.kind
                 AND game_house_properties.content_digest=EXCLUDED.content_digest
             RETURNING world_id,house_key,rent_gold,ownership_generation
         ), anchors AS (
             INSERT INTO game_house_ownership(world_id,house_key,ownership_revision,acquisition_receipt_ref)
             SELECT world_id,house_key,ownership_generation,game_character_uuid_v7() FROM properties
             ON CONFLICT(world_id,house_key) DO NOTHING
         )
         INSERT INTO game_house_auctions(auction_id,world_id,house_key,first_rent,ends_at)
         SELECT game_character_uuid_v7(),world_id,house_key,rent_gold,statement_timestamp()+interval '1 hour'
           FROM properties",
    )
    .bind(world.as_slice())
    .bind(channel.as_slice())
    .bind(keys)
    .bind(rents)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Start the podium journey from a settled property. The two open auctions
/// remain separate catalogue entries for the player to observe.
async fn prepare_settled_house(
    database: &mut sqlx::PgConnection,
    world: &[u8; 16],
    channel: &[u8; 16],
    character: &[u8; 16],
    rent: i64,
) -> TestResult {
    let mut tx = database.begin().await?;
    sqlx::query(
        "WITH activation AS (
            SELECT world_id,server_artifact_digest FROM game_content_activations
            WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
            ORDER BY activation_sequence DESC LIMIT 1
         ), property AS (
            INSERT INTO game_house_properties AS current_property(world_id,house_key,kind,state,rent_gold,content_digest,
                owner_character_id,owner_account_id,acquisition_receipt_ref,paid_until)
            SELECT a.world_id,$3,'private_house',3,$4,a.server_artifact_digest,
                c.character_id,c.account_id,game_character_uuid_v7(),statement_timestamp()+interval '30 days'
            FROM activation a JOIN game_character_roots c USING(world_id)
            WHERE c.character_id=encode($5,'hex')::uuid
            ON CONFLICT (world_id,house_key) DO UPDATE SET
                state=EXCLUDED.state, owner_character_id=EXCLUDED.owner_character_id,
                owner_account_id=EXCLUDED.owner_account_id, acquisition_receipt_ref=EXCLUDED.acquisition_receipt_ref,
                paid_until=EXCLUDED.paid_until, ownership_generation=current_property.ownership_generation+1,
                revision=current_property.revision+1
            WHERE current_property.state=1 AND current_property.kind=EXCLUDED.kind
              AND current_property.rent_gold=EXCLUDED.rent_gold AND current_property.content_digest=EXCLUDED.content_digest
            RETURNING *
         ), slot AS (
            INSERT INTO game_account_housing_slots(account_id,world_id,house_key)
            SELECT owner_account_id,world_id,house_key FROM property
         )
         INSERT INTO game_house_ownership AS current_owner(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref)
         SELECT world_id,house_key,owner_character_id,ownership_generation,acquisition_receipt_ref
         FROM property
         ON CONFLICT (world_id,house_key) DO UPDATE SET
             owner_character_id=EXCLUDED.owner_character_id, ownership_revision=EXCLUDED.ownership_revision,
             acquisition_receipt_ref=EXCLUDED.acquisition_receipt_ref
         WHERE current_owner.owner_character_id IS NULL
           AND current_owner.ownership_revision+1=EXCLUDED.ownership_revision",
    )
    .bind(world.as_slice())
    .bind(channel.as_slice())
    .bind(OWNED_HOUSE)
    .bind(rent)
    .bind(character.as_slice())
    .execute(&mut *tx)
    .await?;
    let settled: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM game_house_properties p JOIN game_house_ownership o USING (world_id,house_key)
            JOIN game_account_housing_slots a USING (world_id,house_key)
            WHERE p.world_id=encode($1,'hex')::uuid AND p.house_key=$2 AND p.state=3
              AND p.owner_character_id=encode($3,'hex')::uuid AND p.owner_character_id=o.owner_character_id
              AND p.owner_account_id=a.account_id AND p.ownership_generation=o.ownership_revision
              AND p.acquisition_receipt_ref=o.acquisition_receipt_ref
              AND p.content_digest=(SELECT server_artifact_digest FROM game_content_activations
                  WHERE world_id=p.world_id AND channel_id=encode($4,'hex')::uuid
                  ORDER BY activation_sequence DESC LIMIT 1)
         )",
    )
    .bind(world.as_slice())
    .bind(OWNED_HOUSE)
    .bind(character.as_slice())
    .bind(channel.as_slice())
    .fetch_one(&mut *tx)
    .await?;
    if !settled {
        return Err("W18 fixture has no settled property owned by the admitted character".into());
    }
    tx.commit().await?;
    Ok(())
}

fn authored_owned_house() -> TestResult<(TilePos, TilePos, i64)> {
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/houses/houses-00000-00499.json"
    ))?;
    let house = catalogue["houses"]
        .as_array()
        .and_then(|houses| houses.iter().find(|house| {
            house["identity"]["key"] == OWNED_HOUSE
                && house["town"]["key"] == TOWN_KEY
                && house["kind"] == "private_house"
        }))
        .ok_or("W18 authored owned House")?;
    let coordinate = |key| {
        house["entrance"][key].as_u64().ok_or("W18 authored House entrance")
    };
    let entrance = TilePos {
        x: u16::try_from(coordinate("x")?)?,
        y: u16::try_from(coordinate("y")?)?,
        floor: -i8::try_from(coordinate("z")?)?,
    };
    // Leave the authored door immediately east of the entrance clear.
    let stock = TilePos {
        x: entrance.x.checked_add(2).ok_or("W18 stock coordinate overflow")?,
        ..entrance
    };
    let position = serde_json::json!([stock.x, stock.y, -stock.floor]);
    if !house["tiles"].as_array().is_some_and(|tiles| tiles.contains(&position)) {
        return Err("W18 stock cell is absent from the authored House".into());
    }
    Ok((
        entrance,
        stock,
        house["rent_gold"].as_i64().filter(|rent| *rent > 0).ok_or("W18 authored rent")?,
    ))
}

async fn assign_fixture_house(clients: &SeamClients<'_>) -> TestResult {
    use crate::durability::house_scope_handoff::{
        HouseId, HouseScopeAssignmentCommand, HouseScopeAssignmentOutcome,
        HouseScopeAssignmentRequest,
    };
    use crate::durability::runtime_scope_assignment::{
        ControlActor, NodeRegistrationFact, OperationKey,
    };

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
    let house = HouseId::new(WorldId::decode(&clients.world)?, OWNED_HOUSE)
        .ok_or("W18 House identity")?;
    sqlx::query(
        "INSERT INTO game_control_house_scope_grants(control_role,world_id,house_key,operation)
         VALUES(session_user,encode($1,'hex')::uuid,$2,1) ON CONFLICT DO NOTHING",
    )
    .bind(clients.world.as_slice())
    .bind(OWNED_HOUSE)
    .execute(&mut database)
    .await?;
    let target = NodeRegistrationFact::new(
        crate::foundation::NodeId::decode(&node)?,
        revision.parse()?,
    );
    let root = crate::durability::DurabilityRoot::connect_test_runtime(clients.url)?;
    root.maintain_ready_once().await?;
    let outcome = root
        .assign_house_scope(HouseScopeAssignmentRequest {
            operation_key: OperationKey::from_bytes([0xc8; 32]),
            actor: ControlActor::new(&role).map_err(|error| format!("W18 control actor: {error:?}"))?,
            actor_role: role,
            command: HouseScopeAssignmentCommand::Assign { house, target },
        })
        .await
        .map_err(|error| format!("W18 scope assignment: {error:?}"))?;
    if !matches!(outcome, HouseScopeAssignmentOutcome::Committed(_) | HouseScopeAssignmentOutcome::Replayed) {
        return Err(format!("W18 scope assignment refused: {outcome:?}").into());
    }
    Ok(())
}

async fn place_fixture_at_entrance(clients: &SeamClients<'_>, at: TilePos) -> TestResult {
    // Let the real logout owner create the position's world and content pins.
    let mut staging = connect_character(clients, 0xc7, FIXTURE_CHARACTER).await?;
    let reply = staging.session_mut().logout().await?;
    if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("W18 entrance fixture logout observed={reply:?}").into());
    }
    drop(staging);
    wait_character_released(clients, FIXTURE_CHARACTER).await?;

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let saved = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid",
    )
    .bind(i32::from(at.x))
    .bind(i32::from(at.y))
    .bind(-i16::from(at.floor))
    .bind(clients.characters[FIXTURE_CHARACTER].as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut database)
    .await?;
    if saved.rows_affected() != 1 {
        return Err("W18 entrance fixture has no saved position after terminal logout".into());
    }
    Ok(())
}

async fn enter_house(
    client: &mut DevClientSession,
    world: &BundleWorld,
    entrance: TilePos,
    house: &str,
) -> TestResult {
    use oteryn_dev_client::client_runtime::house_transfer as transfer;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| at == entrance)
        .ok_or("step-2 no route to the authored House entrance")?;
    walk(client, world, &path).await?;
    let payload = transfer::encode_house_transfer_intent(&transfer::HouseTransferIntent {
        exit: false,
        house: house.to_owned(),
    })
    .map_err(|error| format!("step-2 transfer encoding: {error:?}"))?;
    let response = super::character_prep::command_unless_busy(client, transfer::CAPABILITY_HOUSE_TRANSFER_V1,
        transfer::COMMAND_TYPE_HOUSE_TRANSFER,
        &payload,
    ).await?;
    let ack = transfer::decode_house_transfer_ack(&response.payload).map_err(|error| {
        format!("step-2 HOUSE TRANSFER status={:?} decode={error:?}", response.status)
    })?;
    if response.status != CommandStatus::Accepted || ack.house.as_deref() != Some(house) {
        return Err(format!("step-2 HOUSE TRANSFER house={house} observed={ack:?}").into());
    }
    evidence(&format!("W18_CHECK step=2 command=HOUSE_TRANSFER house={house} status=Accepted"));
    Ok(())
}

/// Seed one piece of existing House stock. Native WRAP and UNWRAP will move
/// it through player custody before the podium command reads the wire UUID.
async fn place_fixture_stock(
    database: &mut sqlx::PgConnection,
    world: &[u8; 16],
    character: &[u8; 16],
    at: TilePos,
) -> TestResult {
    let mut tx = database.begin().await?;
    // The podium dispatch fixture uses the same legacy House custody rows.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let position = [i32::from(at.x), i32::from(at.y), -i32::from(at.floor)]
        .map(i32::to_be_bytes)
        .concat();
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3)
         ON CONFLICT DO NOTHING",
    )
    .bind(world.as_slice())
    .bind(OWNED_HOUSE)
    .bind(&position)
    .execute(&mut *tx)
    .await?;
    let stock = sqlx::query(
        "WITH item AS (
            INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
              definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
            VALUES (game_character_uuid_v7(),encode($1,'hex')::uuid,'Item',$2,'definition-r1',
                    1,1,game_character_uuid_v7())
            RETURNING item_instance_id,world_id
         ), location AS (
            INSERT INTO game_item_house_interior_locations
            SELECT item_instance_id,world_id,$3,$4,1,game_character_uuid_v7() FROM item
            RETURNING *
         )
         INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,
              reclaim_subject_character_id,placement_transaction_id,provenance_revision)
         SELECT item_instance_id,world_id,house_key,encode($5,'hex')::uuid,
              placed_transaction_id,1 FROM location",
    )
    .bind(world.as_slice())
    .bind(PODIUM_KEY)
    .bind(OWNED_HOUSE)
    .bind(&position)
    .bind(character.as_slice())
    .execute(&mut *tx)
    .await?;
    if stock.rows_affected() != 1 {
        return Err("W18 fixture did not place one podium in the settled House".into());
    }
    tx.commit().await?;
    Ok(())
}

async fn furniture_action(
    client: &mut DevClientSession,
    expected_name: &str,
    action: oteryn_protocol_oteryn::house_wrap::Action,
    item: Option<[u8; 16]>,
    position: TilePos,
) -> TestResult<([u8; 16], u64)> {
    use oteryn_protocol_oteryn::house_wrap as wrap;
    let handles = client
        .selected_capabilities()
        .contains(&wrap::CAPABILITY_HOUSE_WRAP_CATALOGUE_HANDLES_V1);
    let query = wrap::encode_catalogue_query(0).ok_or("step-3 furniture catalogue request")?;
    // STALE answers an old revision, ACL revision or item handle, so the list is read again and the
    // new state is sent. A STALE for a state that did not change is a server fault, not a retry.
    let mut refused: Option<(
        wrap::Request,
        Option<oteryn_protocol_oteryn::item_view::ItemHandle>,
    )> = None;
    let command_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let response = loop {
            let response = super::character_prep::command_unless_busy(
                client,
                wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
                wrap::COMMAND_WRAP,
                &query,
            )
            .await?;
            if response.status == CommandStatus::Accepted {
                break response;
            }
            let refusal = wrap::Reply::decode(&response.payload);
            // The list only reads. The server answers it Rejected without a payload when the durable
            // read is unavailable (busy holder), and STALE asks the player to open the list again.
            // Every other refusal is an answer.
            let unavailable =
                response.status == CommandStatus::Rejected && response.payload.is_empty();
            let stale = refusal == Some(wrap::Reply::Refused(wrap::Refusal::Stale));
            if !(unavailable || stale) || tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "step-3 furniture catalogue status={:?} refusal={refusal:?} payload={:?}",
                    response.status, response.payload
                )
                .into());
            }
            evidence(&format!(
                "W18_RETRY step=3 furniture-catalogue refusal={refusal:?} unavailable={unavailable}"
            ));
            client.service_liveness(Duration::from_millis(250)).await?;
        };
        let (catalogue, item_handles) = if handles {
            wrap::Catalogue::decode_with_handles(&response.payload)
                .ok_or("step-3 furniture catalogue with handles")?
        } else {
            (
                wrap::Catalogue::decode(&response.payload).ok_or("step-3 furniture catalogue")?,
                Vec::new(),
            )
        };
        let index = catalogue
            .entries
            .iter()
            .position(|entry| {
                entry.action == action
                    && entry.name.eq_ignore_ascii_case(expected_name)
                    && item.is_none_or(|item| entry.item == item)
            })
            .ok_or_else(|| {
                format!("step-3 furniture catalogue did not return {expected_name} for {action:?}")
            })?;
        let mut request = catalogue
            .request(index)
            .ok_or("step-3 furniture catalogue entry")?;
        request.position = [
            i32::from(position.x),
            i32::from(position.y),
            -i32::from(position.floor),
        ];
        let handle = item_handles.get(index).copied().flatten();
        if let Some((old, old_handle)) = refused.replace((request, handle))
            && (old, old_handle) == (request, handle)
        {
            return Err(format!(
                "step-3 furniture {action:?} refused Stale, but the list still gives revision={} acl_revision={} \
                 handle={handle:?}: nothing was stale. The server also answers Stale for a failed or busy \
                 durable write; see event=house_wrap_failed in the node log",
                request.expected_revision, request.acl_revision
            )
            .into());
        }
        let expected_revision = request
            .expected_revision
            .checked_add(1)
            .ok_or("step-3 furniture revision overflow")?;
        let id = request.item;
        let payload = if handles {
            request.encode_with_handle(handle.ok_or("step-3 furniture handle absent")?)
        } else {
            request.encode()
        };
        let response = super::character_prep::command_unless_busy(
            client,
            wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
            wrap::COMMAND_WRAP,
            &payload,
        )
        .await?;
        let outcome = wrap::Reply::decode(&response.payload);
        if response.status == CommandStatus::Rejected
            && outcome == Some(wrap::Reply::Refused(wrap::Refusal::Stale))
            && tokio::time::Instant::now() < command_deadline
        {
            evidence(&format!(
                "W18_RETRY step=3 furniture {action:?} refusal=Stale revision={} acl_revision={} handle={handle:?}",
                request.expected_revision, request.acl_revision
            ));
            continue;
        }
        if response.status != CommandStatus::Accepted
            || outcome != Some(wrap::Reply::Committed(expected_revision))
        {
            return Err(format!(
                "step-3 furniture {action:?} status={:?} reply={outcome:?}",
                response.status
            )
            .into());
        }
        return Ok((id, expected_revision));
    }
}

async fn podium_command(
    client: &mut DevClientSession,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::house_podium as podium;
    let response = super::character_prep::command_unless_busy(client, podium::CAPABILITY_HOUSE_PODIUM_V1, command, payload)
        .await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!("podium command {command} status={:?}", response.status).into());
    }
    Ok(response.payload)
}

fn podium_projection(client: &DevClientSession, bytes: &[u8]) -> TestResult<Option<oteryn_protocol_oteryn::house_podium::Projection>> {
    use oteryn_protocol_oteryn::house_podium as podium;
    let caps = client.selected_capabilities();
    let result = if caps.contains(&podium::CAPABILITY_HOUSE_PODIUM_PROJECTION_V2) {
        podium::FullProjection::decode(bytes).map(|projection| projection.map(|entry| entry.display))
    } else if caps.contains(&podium::CAPABILITY_HOUSE_PODIUM_FLAGS_V1) {
        podium::Projection::decode_flagged(bytes).map(|projection| projection.map(|(display, _)| display))
    } else {
        podium::Projection::decode(bytes)
    };
    result.ok_or_else(|| "podium received malformed negotiated projection".into())
}

async fn change_display(client: &mut DevClientSession, item: [u8; 16]) -> TestResult<oteryn_protocol_oteryn::house_podium::Projection> {
    use oteryn_protocol_oteryn::house_podium as podium;
    let query = podium_command(client, podium::COMMAND_QUERY, &item).await?;
    if podium_projection(client, &query)?.is_some() {
        return Err("step-3 furnished podium was expected to start empty".into());
    }
    let set = podium::SetRequest {
        item, expected_revision: 0, display_kind: 3, direction: 2, key: DISPLAY_KEY.to_owned(),
    };
    let request = if client.selected_capabilities().contains(&podium::CAPABILITY_HOUSE_PODIUM_FLAGS_V1) {
        set.encode_flagged(podium::DisplayFlags::default())
    } else {
        set.encode()
    }.ok_or("step-4 podium set encoding")?;
    let reply = podium_command(client, podium::COMMAND_SET, &request).await?;
    if podium::SetResult::decode(&reply) != Some(podium::SetResult::Accepted { revision: 1 }) {
        return Err(format!("step-4 podium set observed={:?}", podium::SetResult::decode(&reply)).into());
    }
    let expected = podium::Projection {
        podium_kind: 3, display_kind: set.display_kind, direction: set.direction,
        revision: 1, key: set.key,
    };
    let show = podium_command(client, podium::COMMAND_PROJECTION, &item).await?;
    if podium_projection(client, &show)?.as_ref() != Some(&expected) {
        return Err("step-4 podium projection did not match the accepted display".into());
    }
    let stale = podium_command(client, podium::COMMAND_SET, &request).await?;
    if podium::SetResult::decode(&stale) != Some(podium::SetResult::Refused(podium::SetRefusal::Changed)) {
        return Err(format!("step-5 stale podium set observed={:?}", podium::SetResult::decode(&stale)).into());
    }
    let unchanged = podium_command(client, podium::COMMAND_PROJECTION, &item).await?;
    if podium_projection(client, &unchanged)?.as_ref() != Some(&expected) {
        return Err("step-5 stale set changed the podium projection".into());
    }
    Ok(expected)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    // A Bestiary entry needs the character's progression, which a new character lacks.
    character_prep::declare_seeded(
        "W18.full",
        "level-100-sorcerer,completed-rat-bestiary-entry",
        "a podium shows only a completed creature, and 250 rat kills do not fit the row",
    );
    let owner =
        character_prep::dedicated_character(clients, "NODE_BOOT_C02_SORCERER_ACCOUNT").await?;
    let (accounts, characters) = owner.replace_slot(clients, FIXTURE_CHARACTER)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::prepare_build(clients, FIXTURE_CHARACTER, 100, "sorcerer").await?;
    let auction_keys = prepare_open_auctions(clients).await?;
    let (entrance, stock, rent) = authored_owned_house()?;
    prepare_settled_house(
        &mut sqlx::PgConnection::connect(clients.url).await?,
        &clients.world,
        &clients.channel,
        &clients.characters[FIXTURE_CHARACTER],
        rent,
    )
    .await?;
    assign_fixture_house(clients).await?;
    let bundle = full_e2ef7::qualification_world(clients)?;
    if bundle.facts().house_id(stock).is_none()
        || !bundle.base().tile(stock.x, stock.y, stock.floor).is_some_and(|tile| tile.walkable())
    {
        return Err("W18 stock tile is outside the authored walkable House interior".into());
    }
    place_fixture_stock(
        &mut sqlx::PgConnection::connect(clients.url).await?,
        &clients.world,
        &clients.characters[FIXTURE_CHARACTER],
        stock,
    )
    .await?;
    // A podium shows only a creature whose Bestiary entry the owner has completed.
    super::full_row_p01::charm_fixture::complete(clients, FIXTURE_CHARACTER, DISPLAY_KEY).await?;
    place_fixture_at_entrance(clients, entrance).await?;
    let mut client = connect_character(clients, 0xc8, FIXTURE_CHARACTER).await?;
    let admitted = tile(client.world_spatial().actor_position)?;
    if admitted != entrance {
        return Err(format!("W18 admission restored {admitted:?}, expected entrance {entrance:?}").into());
    }
    if !client
        .selected_capabilities()
        .contains(&house_wire::CAPABILITY_HOUSE_V1)
        || !client
            .selected_capabilities()
            .contains(&oteryn_protocol_oteryn::house_podium::CAPABILITY_HOUSE_PODIUM_V1)
    {
        return Err(format!(
            "step-1 admission missing house/podium capability; selected={:?}",
            client.selected_capabilities()
        )
        .into());
    }
    let world = WorldId::decode(&clients.world)?;
    let query = house::query(*world.as_bytes(), TOWN_KEY, None)?;
    let response = raw_feature::send(client.session_mut(), &query).await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!(
            "step-1 HOUSE QUERY observed status={:?} payload={:?}; server needs an accepted house catalogue page",
            response.status, response.payload
        ).into());
    }
    let page = house::page(&response.payload).map_err(|error| format!("step-1 HOUSE QUERY: {error}"))?;
    evidence(&format!(
        "W18_CHECK step=1 command=HOUSE_QUERY status=Accepted rows={} owned={}",
        page.rows.len(),
        page.rows.iter().filter(|row| row.owned).count()
    ));
    let now_ms = u64::try_from(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
    )?;
    for key in &auction_keys {
        if !page.rows.iter().any(|row| {
            &row.house == key && row.state == 2 && auction_is_open(row.ends, now_ms)
        }) {
            return Err(format!("step-1 HOUSE QUERY omitted the open Thais auction {key}").into());
        }
    }
    evidence(&format!("W18_CHECK step=1 open_catalogue_auctions={}", auction_keys.len()));
    if let Some(owned) = page.rows.iter().find(|row| row.owned && row.house == OWNED_HOUSE) {
        use oteryn_protocol_oteryn::{house_podium as podium, house_transfer, house_wrap};
        enter_house(&mut client, bundle, entrance, &owned.house).await?;
        let (item, _) = furniture_action(&mut client, PODIUM_NAME, house_wrap::Action::Wrap, None, stock).await?;
        let kit = format!("{PODIUM_NAME} kit");
        let (item, revision) = furniture_action(&mut client, &kit, house_wrap::Action::Unwrap, Some(item), stock).await?;
        evidence(&format!("W18_CHECK step=3 furnished_podium item_revision={revision}"));
        let expected = change_display(&mut client, item).await?;
        let (logout, detail, _, _) = logout_once(&mut client).await?;
        if logout != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err(format!("step-6 logout observed={detail}").into());
        }
        drop(client);
        let mut fresh = connect_character(clients, 0xc9, FIXTURE_CHARACTER).await?;
        if fresh.session_mut().gated_snapshot(house_transfer::STATE_DOMAIN_HOUSE_SCOPE).is_none() {
            enter_house(&mut fresh, bundle, entrance, &owned.house).await?;
        }
        let after = podium_command(&mut fresh, podium::COMMAND_PROJECTION, &item).await?;
        if podium_projection(&fresh, &after)?.as_ref() != Some(&expected) {
            return Err("step-6 fresh admission did not retain the podium display".into());
        }
        let (logout, detail, _, _) = fixture_logout_retrying_busy(&mut fresh).await?;
        if logout != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err(format!("step-6 final logout observed={detail}").into());
        }
        return Ok(());
    }
    let Some(auction) = page.rows.iter().find(|row| auction_is_open(row.ends, now_ms)) else {
        return Err(format!(
            "step-1 HOUSE QUERY observed Accepted/Ok with {} rows and 0 owned/open-auction houses; server needs an open auction or a house already won by the player",
            page.rows.len()
        )
        .into());
    };
    let bid = house::mutation(*world.as_bytes(), &auction.house, auction.revision, &house::Action::Bid(1))?;
    let response = raw_feature::send(client.session_mut(), &bid).await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!(
            "step-1 HOUSE BID house={} maximum=1 observed status={:?} payload={:?}; server needs a terminal bid reply",
            auction.house, response.status, response.payload
        )
        .into());
    }
    let (disposition, revision) = house::result(&response.payload).map_err(|error| {
        format!(
            "step-1 HOUSE BID house={} undecodable reply={:?}: {error}",
            auction.house, response.payload
        )
    })?;
    evidence(&format!(
        "W18_CHECK step=1 command=HOUSE_BID house={} maximum=1 status=Accepted disposition={} revision={revision}",
        auction.house, disposition
    ));
    Err(format!(
        "step-1 HOUSE BID house={} maximum=1 observed status=Accepted disposition={} revision={revision}; character still has no owned house/podium, server needs sufficient legitimately earned funds and a settled auction",
        auction.house, disposition
    )
    .into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(45), verdict::observe(journey(clients))).await;
    let failure = match result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(_) => Some("step-1 journey timeout after a real house command attempt".into()),
    };
    if let Some(error) = failure {
        evidence(&format!("W18_GAP observed={error}"));
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W18.full status=FAIL seconds={:.3} evidence={}",
            started.elapsed().as_secs_f64(),
            error.replace(char::is_whitespace, "_")
        ));
    } else {
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W18.full status=PASS seconds={:.3}",
            started.elapsed().as_secs_f64()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn w18_fixture_prepares_auctions_and_ownership_for_boot_admitted_properties() -> TestResult {
        use crate::bestiary_postgres_harness::{self as fixture, Harness};

        let Some(admin) = fixture::configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || -> Result<(), String> {
                fixture::runtime().map_err(fixture::debug)?.block_on(async {
                    let h = Harness::create(admin, "w18_open_auctions", false).await?;
                    let result: TestResult = async {
                        let world = fixture::id(fixture::WORLD);
                        let channel = fixture::id(fixture::CHANNEL);
                        let digest = [1_u8; 32];
                        sqlx::query(
                            "INSERT INTO game_control_scope_grants VALUES
                             (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
                        )
                        .bind(world.as_slice())
                        .bind(channel.as_slice())
                        .execute(&h.pool)
                        .await?;
                        sqlx::query(
                            "SELECT game_content_record_activation(
                                encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $3, $3)",
                        )
                        .bind(world.as_slice())
                        .bind(channel.as_slice())
                        .bind(digest.as_slice())
                        .execute(&h.pool)
                        .await?;
                        let keys: [String; 2] = ["oteryn:content.house.alai_flats_flat_01".into(),
                                    "oteryn:content.house.alai_flats_flat_02".into()];
                        let rents = [100_i64, 200];
                        let (_, stock, rent) = authored_owned_house()?;
                        let admitted_keys = [keys[0].clone(), OWNED_HOUSE.to_owned()];
                        sqlx::query(
                            "WITH admitted AS (
                                 INSERT INTO game_house_properties
                                    (world_id,house_key,kind,rent_gold,content_digest)
                                 SELECT encode($1,'hex')::uuid,house_key,'private_house',rent,$4
                                 FROM unnest($2::text[],$3::bigint[]) AS house(house_key,rent)
                                 RETURNING world_id,house_key,ownership_generation
                             )
                             INSERT INTO game_house_ownership
                                (world_id,house_key,ownership_revision,acquisition_receipt_ref)
                             SELECT world_id,house_key,ownership_generation,game_character_uuid_v7()
                             FROM admitted",
                        )
                        .bind(world.as_slice())
                        .bind(admitted_keys.as_slice())
                        .bind([rents[0], rent].as_slice())
                        .bind(digest.as_slice())
                        .execute(&h.pool)
                        .await?;
                        let mut connection = h.pool.acquire().await?;
                        open_fixture_auctions(&mut connection, &world, &channel, &keys, &rents).await?;
                        let open_keys: Vec<String> = sqlx::query_scalar(
                            "SELECT p.house_key FROM game_house_properties p
                             JOIN game_house_auctions a USING (world_id, house_key)
                             WHERE world_id=encode($1,'hex')::uuid AND p.state=2
                               AND NOT a.settled AND a.ends_at > statement_timestamp()
                             ORDER BY p.house_key",
                        )
                        .bind(world.as_slice())
                        .fetch_all(&mut *connection)
                        .await?;
                        assert_eq!(open_keys, keys);
                        let character = fixture::id(fixture::CHARACTER);
                        prepare_settled_house(&mut connection, &world, &channel, &character, rent).await?;
                        prepare_settled_house(&mut connection, &world, &channel, &character, rent).await?;
                        let settled: bool = sqlx::query_scalar(
                            "SELECT EXISTS (
                                SELECT 1 FROM game_house_properties p JOIN game_house_ownership o USING (world_id,house_key)
                                WHERE p.world_id=encode($1,'hex')::uuid AND p.house_key=$2
                                  AND p.state=3 AND o.owner_character_id=encode($3,'hex')::uuid
                                  AND p.ownership_generation=2 AND o.ownership_revision=2
                            )",
                        )
                        .bind(world.as_slice())
                        .bind(OWNED_HOUSE)
                        .bind(character.as_slice())
                        .fetch_one(&mut *connection)
                        .await?;
                        assert!(settled, "W18 must have settled ownership alongside the open auctions");
                        place_fixture_stock(&mut connection, &world, &character, stock).await?;
                        let placed: i64 = sqlx::query_scalar(
                            "SELECT count(*) FROM game_item_house_interior_locations l
                             JOIN game_item_instances i USING (item_instance_id, world_id)
                             WHERE l.world_id=encode($1,'hex')::uuid AND l.house_key=$2
                               AND i.definition_production_key=$3",
                        )
                        .bind(world.as_slice())
                        .bind(OWNED_HOUSE)
                        .bind(PODIUM_KEY)
                        .fetch_one(&mut *connection)
                        .await?;
                        assert_eq!(placed, 1, "the settled House starts with one podium to furnish");
                        Ok(())
                    }.await;
                    h.cleanup().await?;
                    result
                }).map_err(fixture::debug)
            })?
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            .map_err(Into::into)
    }

    #[test]
    fn journey_regression_rejects_ended_housing_auctions() {
        assert!(auction_is_open(Some(101), 100));
        assert!(!auction_is_open(Some(100), 100));
        assert!(!auction_is_open(Some(99), 100));
        assert!(!auction_is_open(None, 100));
    }

    #[test]
    fn house_query_and_bid_use_protocol_canonical_wire() -> TestResult {
        let mut world = [0x11; 16];
        world[6] = 0x71;
        world[8] = 0x91;
        let query = house::query(world, TOWN_KEY, None)?.payload;
        assert_eq!(
            house_wire::decode_house_query(&query)
                .map_err(|error| format!("query decode: {error:?}"))?
                .world,
            world
        );
        let bid = house::mutation(world, "oteryn:content.house.main_street_1", 0, &house::Action::Bid(37))?.payload;
        let decoded = house_wire::decode_house_intent(&bid)
            .map_err(|error| format!("bid decode: {error:?}"))?;
        assert_eq!(decoded.world, world);
        assert_eq!(decoded.house, "oteryn:content.house.main_street_1");
        assert_eq!(decoded.action, house_wire::HouseAction::Bid(37));
        Ok(())
    }

    #[test]
    fn house_page_parser_retains_acquisition_facts() -> TestResult {
        let house = "oteryn:content.house.main_street_1";
        let bytes = house_wire::encode_house_page(
            &[house_wire::HouseSummary {
                details: None,
                house: house.into(),
                kind: house_wire::HouseKind::PrivateHouse,
                state: 2,
                rent: 1,
                revision: 0,
                acl_revision: 1,
                owned: true,
                move_out_ms: None,
                price: 1,
                ends_ms: Some(1234),
                own_maximum: None,
            }],
            None,
            false,
        ).map_err(|error| format!("house page encoding: {error:?}"))?;
        let page = super::house::page(&bytes)?;
        let [row] = page.rows.as_slice() else {
            return Err("expected one authored house in the acquisition page".into());
        };
        assert_eq!(row.house, house);
        assert_eq!(row.state, 2);
        assert!(row.owned);
        assert_eq!(row.ends, Some(1234));
        Ok(())
    }
}
