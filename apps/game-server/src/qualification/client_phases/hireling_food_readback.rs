//! E12's delivered meal and fresh-session readback, using the served World and Inbox.
use super::super::*;
use super::management_command;
use crate::foundation::GameSessionId;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{house, house_transfer, raw_feature};
use oteryn_protocol_oteryn::{depot_search as depot, hireling::management, logout, world_object};
use sqlx::Connection;

pub(super) const MEAL: &str = "carrot pie";
const CARROT_PIE: u32 = 29409;

pub(super) async fn owned_house(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    client: &mut DevClientSession,
) -> TestResult<house::Row> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let key: String = sqlx::query_scalar(
        "SELECT p.house_key FROM game_house_properties p
         JOIN game_durability_reconnect_sessions s
           ON s.world_id=p.world_id AND s.character_id=p.owner_character_id
         WHERE s.game_session_id=encode($1,'hex')::uuid
           AND p.kind='private_house' AND p.state=3 ORDER BY p.house_key LIMIT 1",
    )
    .bind(client.join_snapshot().game_session_id.as_bytes().as_slice())
    .fetch_optional(&mut db)
    .await?
    .ok_or("no settled private house for the admitted character")?;
    let (town, house_id) = authored_house(&key)?;
    let owned = query_owned_house(client, clients.world, &town, &key).await?;
    let scope = client
        .session_mut()
        .gated_snapshot(house_transfer::STATE_DOMAIN_HOUSE_SCOPE)
        .map(|snapshot| house_transfer::decode_house_transfer_ack(&snapshot.payload))
        .transpose()
        .map_err(|error| format!("decode house scope: {error:?}"))?;
    if scope.as_ref().and_then(|ack| ack.house.as_deref()) != Some(key.as_str()) {
        let (x, y, floor) = owned.entrance.ok_or("house query has no entrance")?;
        let entrance = TilePos {
            x,
            y,
            floor: -floor,
        };
        let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
            at == entrance
        })
        .ok_or("no route to the owned house entrance")?;
        walk_confirmed(client, world, &path).await?;
        transfer(client, &key, false).await?;
    }
    let facts = world.facts();
    let inside = |at| facts.house_id(at) == Some(house_id);
    let from = tile(client.world_spatial().actor_position)?;
    if !inside(from) {
        return Err("admitted House scope placed the character outside the owned house".into());
    }
    let path = route_avoiding(
        world,
        from,
        |at| inside(at) && facts.house_door(at, house_id).is_none(),
        inside,
    )
    .ok_or("no reachable non-door tile in the owned house")?;
    walk_confirmed(client, world, &path).await?;
    Ok(owned)
}

async fn walk_confirmed(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("route lost its landing tile")?;
        let outcome = client.step(direction).await?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || tile(client.world_spatial().actor_position)? != expected
        {
            return Err(format!("E12 step {direction:?} from {from:?} failed: {outcome:?}").into());
        }
        verdict::Harness::global().progress("walk");
        // Use the duration committed by the server for this step's pacing.
        client
            .session_mut()
            .service_liveness_discarding_events(Duration::from_millis(u64::from(
                outcome.step_wait_ms,
            )))
            .await?;
    }
    Ok(())
}

fn authored_house(key: &str) -> TestResult<(String, u32)> {
    for catalogue in [
        include_str!("../../../../../content/houses/houses-00000-00499.json"),
        include_str!("../../../../../content/houses/houses-00500-00994.json"),
    ] {
        let catalogue: serde_json::Value = serde_json::from_str(catalogue)?;
        if let Some(row) = catalogue["houses"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["identity"]["key"] == key))
        {
            let town = row["town"]["key"].as_str().ok_or("house town key")?;
            let id = row["provenance"]["engine_house"]["house_id"]
                .as_u64()
                .ok_or("authored house ID")?;
            return Ok((town.to_owned(), u32::try_from(id)?));
        }
    }
    Err(format!("house {key} absent from the authored catalogue").into())
}

async fn query_owned_house(
    client: &mut DevClientSession,
    world: [u8; 16],
    town: &str,
    key: &str,
) -> TestResult<house::Row> {
    let mut cursor = None;
    for _ in 0..1024_usize.div_ceil(oteryn_protocol_oteryn::house::PAGE_SIZE) {
        let query = house::query(world, town, cursor.as_deref())?;
        let reply = raw_feature::send(client.session_mut(), &query).await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("house query refused: {:?}", reply.status).into());
        }
        let page = house::page(&reply.payload)?;
        if let Some(row) = page
            .rows
            .into_iter()
            .find(|row| row.house == key && row.owned && row.state == 3)
        {
            return Ok(row);
        }
        if page.cursor.is_none() || page.cursor == cursor {
            break;
        }
        cursor = page.cursor;
    }
    Err(format!("house query did not return {key} as owned").into())
}

async fn transfer(client: &mut DevClientSession, house: &str, exit: bool) -> TestResult {
    let request =
        house_transfer::encode_house_transfer_intent(&house_transfer::HouseTransferIntent {
            exit,
            house: house.to_owned(),
        })
        .map_err(|error| format!("encode house transfer: {error:?}"))?;
    for attempt in 1..=3 {
        let reply = client
            .session_mut()
            .gated_command(
                house_transfer::CAPABILITY_HOUSE_TRANSFER_V1,
                house_transfer::COMMAND_TYPE_HOUSE_TRANSFER,
                &request,
            )
            .await?;
        let refusal = house_transfer::decode_house_transfer_refusal(&reply.payload);
        if reply.status == CommandStatus::Accepted
            && house_transfer::decode_house_transfer_ack(&reply.payload)
                .is_ok_and(|ack| ack.house.as_deref() == (!exit).then_some(house))
        {
            return Ok(());
        }
        if reply.status == CommandStatus::Rejected
            && refusal == Some(house_transfer::HouseTransferRefusal::Busy)
            && attempt < 3
        {
            evidence(&format!(
                "E12 house-transfer exit={exit} retry_after_busy attempt={attempt}"
            ));
        } else {
            return Err(format!(
                "house transfer exit={exit} status={:?} refusal={refusal:?}",
                reply.status
            )
            .into());
        }
    }
    Err("house transfer retry budget exhausted".into())
}

pub(super) async fn finish(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    mut client: DevClientSession,
    owned: house::Row,
    active: management::Entry,
) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let cook_session = client.join_snapshot().game_session_id;
    let delivered: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(r.food_item_instance_id) FROM game_hireling_food_receipts r
         JOIN game_item_character_inbox_locations i ON i.item_instance_id=r.food_item_instance_id
           AND i.character_id=r.character_id
         WHERE r.game_session_id=encode($1,'hex')::uuid AND r.hireling_id=encode($2,'hex')::uuid
           AND r.item_id=$3 LIMIT 2",
    )
    .bind(cook_session.as_bytes().as_slice())
    .bind(active.hireling.as_slice())
    .bind(i64::from(CARROT_PIE))
    .fetch_all(&mut db)
    .await?;
    let [meal] = delivered.as_slice() else {
        return Err(
            "expected exactly one cooked carrot pie in this hireling customer's Inbox".into(),
        );
    };
    evidence("E12_CHECK cook-delivered-to-inbox PASS");

    transfer(&mut client, &owned.house, true).await?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        near_locker(world, at)
    })
    .ok_or("no route from owned house to a depot locker")?;
    walk_confirmed(&mut client, world, &path).await?;
    let search = full_row_e09::depot_search(&mut client, CARROT_PIE).await?;
    if !matches!(search.results.as_slice(), [row] if (row.inbox, row.depot, row.stash) == (1, 0, 0))
    {
        return Err(format!("carrot pie not found exclusively in the Inbox: {search:?}").into());
    }
    let reference = provisioning::item_reference(&provisioning::item_index()?, CARROT_PIE)?;
    let inventory = client
        .inventory()
        .ok_or("backpack view absent before retrieval")?;
    if inventory
        .entries
        .iter()
        .any(|item| item.item_definition_ref == reference)
    {
        return Err("the backpack already contains carrot pie before retrieval".into());
    }
    let payload = depot::encode_request(depot::Request::Retrieve {
        client_id: CARROT_PIE,
        all: false,
    })
    .map_err(|e| format!("encode carrot pie retrieval: {e:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            depot::CAPABILITY_DEPOT_SEARCH_V1,
            depot::COMMAND_TYPE_DEPOT_SEARCH,
            &payload,
        )
        .await?;
    let retrieved =
        depot::decode_reply(&reply.payload).map_err(|e| format!("decode retrieval: {e:?}"))?;
    if reply.status != CommandStatus::Accepted
        || (retrieved.outcome, retrieved.retrieved) != (depot::Outcome::Retrieved, 1)
    {
        return Err(format!(
            "carrot pie retrieval failed: {:?}/{retrieved:?}",
            reply.status
        )
        .into());
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let handle = loop {
        if let Some(item) = client.inventory().and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == reference)
        }) {
            break item.handle;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("retrieved carrot pie did not appear in the backpack".into());
        }
        client.wait_for_events(remaining).await?;
    };
    evidence("E12_CHECK inbox-meal-retrieved-into-backpack PASS");
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != world_object::UseDisposition::Committed
    {
        return Err(format!("carrot pie use failed: {used:?}").into());
    }
    let session = client.join_snapshot().game_session_id;
    check_meal_condition(&mut db, meal, &session, used.command_id).await?;
    evidence("E12_CHECK exact-delivered-meal-consumed-and-condition-committed PASS");

    if client.session_mut().logout().await?.result != Some(logout::LogoutResult::Accepted) {
        return Err("logout after carrot pie use was refused".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xe2).await?;
    let fresh_session = fresh.join_snapshot().game_session_id;
    if fresh_session == session || fresh_session == cook_session {
        return Err("fresh readback reused a previous session".into());
    }
    let (town, _) = authored_house(&owned.house)?;
    let fresh_house = query_owned_house(&mut fresh, clients.world, &town, &owned.house).await?;
    let (status, reply) = management_command(&mut fresh, management::Request::List)
        .await
        .map_err(Box::new)?;
    if fresh_house != owned || !same_hireling(status, reply.as_ref(), &active) {
        return Err(
            "fresh admission did not retain the owned house and exact active hireling outfit"
                .into(),
        );
    }
    check_meal_condition(&mut db, meal, &session, used.command_id).await?;
    if fresh.session_mut().logout().await?.result != Some(logout::LogoutResult::Accepted) {
        return Err("logout after E12 readback was refused".into());
    }
    evidence("E12_CHECK house-outfit-and-food-condition-after-fresh-admission PASS");
    Ok(())
}

fn same_hireling(
    status: CommandStatus,
    reply: Option<&management::Reply>,
    active: &management::Entry,
) -> bool {
    status == CommandStatus::Accepted
        && matches!(reply, Some(management::Reply::State(entries)) if entries.contains(active))
}

async fn check_meal_condition(
    db: &mut sqlx::PgConnection,
    meal: &[u8],
    session: &GameSessionId,
    command: u64,
) -> TestResult {
    let applied = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(
            SELECT 1 FROM game_item_use_records u
            JOIN game_hireling_gourmet_receipts r USING(transaction_id,character_id)
            JOIN game_hireling_gourmet_state s ON s.last_transaction_id=r.transaction_id
               AND s.character_id=r.character_id
            WHERE u.source_item_instance_id=encode($1,'hex')::uuid
              AND u.game_session_id=encode($2,'hex')::uuid AND u.command_id=$3::text::numeric
              AND u.source_quantity_after=0 AND r.food_id=$4 AND s.attributes_item=$4 AND s.attributes_ms>0
         )",
    )
    .bind(meal)
    .bind(session.as_bytes().as_slice())
    .bind(command.to_string())
    .bind(i32::try_from(CARROT_PIE)?)
    .fetch_one(db)
    .await?;
    if !applied {
        return Err("the exact delivered pie did not produce a persisted gourmet condition".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e12_fresh_readback_requires_exact_hireling_outfit_and_placement() {
        let expected = management::Entry {
            hireling: [1; 16],
            name: "Cook".into(),
            sex: 1,
            look_type: 128,
            colors: [2, 3, 4, 5],
            skills: 2,
            outfits: 0,
            position: Some((100, 200, 7)),
        };
        let check = |entry| {
            same_hireling(
                CommandStatus::Accepted,
                Some(&management::Reply::State(vec![entry])),
                &expected,
            )
        };
        assert!(check(expected.clone()));
        assert!(!check(management::Entry {
            colors: [1, 3, 4, 5],
            ..expected.clone()
        }));
        assert!(!check(management::Entry {
            hireling: [2; 16],
            ..expected.clone()
        }));
        assert!(!check(management::Entry {
            position: None,
            ..expected.clone()
        }));
        assert!(!same_hireling(
            CommandStatus::Rejected,
            Some(&management::Reply::State(vec![expected.clone()])),
            &expected
        ));
    }
}
